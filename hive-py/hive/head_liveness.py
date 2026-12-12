"""A head is stopped only when it is dead, never because a clock ran out.

The dispatcher samples every running head run that has a unit (a vendor head's worker, reviewer or panel run; not a
script card and not an external executor) at most once per CHECK_S: the size of its `head.log`, and the summed CPU
time (utime+stime) and I/O byte counts of the unit's processes but its runner, read through `inspect.Probe`. Any
change from the last sample is activity. With no activity for `quiet_s`, the run gets one `head_quiet` event, which the
runner hands to a live head as it does a wait nudge; activity after it starts the count again. With still no activity
`quiet_s` after that event, the dispatcher stops the unit and ends the run `crashed`, a broken round. A run without a
unit (the popen launcher) is ended only when its process is gone. `quiet_s = 0` turns the stop off."""
from pathlib import Path

from . import store

DEFAULTS = {'quiet_s': 1200}
CHECK_S = 60
KEY = 'head_activity:'
TEXT = ('The hive has seen no activity from this head for {minutes} minutes: no output, no CPU time, no I/O. If you '
        'are still working, go on. With no activity for another {window} minutes the hive stops this head and '
        'retries the card.')

ACTIVE_HEADS = """SELECT r.* FROM runs r JOIN cards c ON c.id=r.card_id
                  WHERE r.status='running' AND r.unit IS NOT NULL AND r.vendor IS NOT c.executor AND c.script IS NULL
                  ORDER BY r.id"""


def config(cfg):
    """The [head_liveness] section with its defaults; refuses a negative or non-numeric quiet_s."""
    section = {**DEFAULTS, **cfg.get('head_liveness', {})}
    quiet = section['quiet_s']
    if isinstance(quiet, bool) or not isinstance(quiet, (int, float)) or quiet < 0:
        raise ValueError(f'config: head_liveness.quiet_s must be a non-negative number, got {quiet!r}')
    return section


def sample(probe, run):
    """[head.log bytes, CPU ticks, I/O bytes] of the run: the CPU and I/O summed over the processes of its unit but
    its runner, whose heartbeat is no work of the head; the log counts 0 bytes until the runner has opened it."""
    cpu = io = 0
    _, pids = probe.unit_pids(run['unit'])
    for pid in pids:
        if pid == run['pid']:
            continue
        used = probe.usage(pid)
        if used is not None:
            cpu, io = cpu + used[0], io + used[1]
    log = Path(run['run_dir']) / 'head.log'
    return [log.stat().st_size if log.is_file() else 0, cpu, io]


def state(conn, run_id):
    """The run's last sample and times {sample, active_at, quiet_at, checked_at}, None before its first check."""
    return store.meta_get(conn, f'{KEY}{run_id}')[0]


def forget_ended(conn):
    """Drop the state of every run that no longer runs; writes only when there is such a state."""
    stale = f"""FROM meta WHERE key>=? AND key<? AND CAST(substr(key, {len(KEY) + 1}) AS INTEGER) NOT IN
                (SELECT id FROM runs WHERE status='running')"""
    bounds = (KEY, KEY[:-1] + ';')
    if conn.execute(f'SELECT 1 {stale} LIMIT 1', bounds).fetchone():
        with store.tx(conn):
            conn.execute(f'DELETE {stale}', bounds)


def step(conn, section, run, current, now):
    """Inside a tx: record the run's sample `current` taken at `now`. Returns 'quiet' when this check journaled its
    `head_quiet` event, 'stop' when the run stayed quiet `quiet_s` past that event, else None."""
    prior = state(conn, run['id'])
    quiet_s = section['quiet_s']
    if prior is None or prior['sample'] != current:
        new, verdict = {'sample': current, 'active_at': now, 'quiet_at': None}, None
    elif prior['quiet_at'] is None and now - prior['active_at'] >= quiet_s:
        minutes = int((now - prior['active_at']) // 60)
        store.event(conn, run['card_id'], 'head_quiet', {
            'run': run['id'], 'round': run['round'], 'role': run['role'], 'quiet_s': round(now - prior['active_at'], 1),
            'live': store.run_live_input(run), 'text': TEXT.format(minutes=minutes, window=int(quiet_s // 60))}, at=now)
        new, verdict = dict(prior, quiet_at=now), 'quiet'
    else:
        new = prior
        verdict = 'stop' if prior['quiet_at'] is not None and now - prior['quiet_at'] >= quiet_s else None
    store.meta_set(conn, f"{KEY}{run['id']}", dict(new, checked_at=now))
    return verdict


def due(conn, run_id, now):
    """Whether the run's last check is CHECK_S or more old, or it has none."""
    prior = state(conn, run_id)
    return prior is None or now - prior['checked_at'] >= CHECK_S
