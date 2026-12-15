"""M4.T1a, the soak's rate measurement: the round of `skyzfs-agent run`
still running at a benchmark window's end.

The benchmark stamps each line of the agent's output as it arrives
(`skz_stamp` in topology-bench.sh), and `run` prints a round's line as
the round ends. So the rounds a row counts are those that completed in
its window, and the round still running at the window's end is the first
one stamped after it, where its start (the stamp less `took_ms`) is
before the end (Codex P2 on #297).

A row's figures are written a few seconds after its window, while the
agent still runs: the line of that round may not have come yet. The
summary, which runs after the agent was stopped, reads the log again
(Codex P2 on #297, the second).
"""


def in_flight(path, end):
    """('took', ms): the round running at `end` and its took_ms;
    ('none', None): the first round stamped after `end` began after it;
    ('not read', None): no round line stamped after `end` in `path`
    (yet, or the agent ended)."""
    first = None
    try:
        with open(path, errors='replace') as f:
            for line in f:
                ts, _, rest = line.rstrip('\n').partition(' ')
                try:
                    t = float(ts)
                except ValueError:
                    continue
                if t > end and rest.startswith('round ') and (first is None or t < first[0]):
                    first = (t, rest.split())
    except OSError:
        pass
    if first is None:
        return 'not read', None
    took = next((x.split('=', 1)[1] for x in first[1] if x.startswith('took_ms=')), '')
    if not took.isdigit():
        return 'not read', None
    if first[0] - int(took) / 1000 < end:
        return 'took', int(took)
    return 'none', None
