#!/usr/bin/env python3
"""The efficiency harness's counting proxy (M4.T0b; docs/skyzfs-m4-t0-plan.md §3).

    put_count.py --listen HOST:PORT --upstream HOST:PORT --bucket B \
        --refs-key KEY --out DIR [--arm FILE --abort-put N --refuse-put M]

It sits in front of MinIO: the daemon's `remote` names the proxy's port,
and every request goes through it unchanged, `Host` included (SigV4 signs
it: the client signs the proxy's address, which MinIO then receives).
It counts HTTP requests, not calls of the store's trait, so the bytes of
the SDK's retries inside one `put` are counted too (plan §3, Q-1).

One line per request to DIR/put-log.tsv, tab-separated, in the order the
requests end (the judge sorts by seq):

    seq ns_begin ns_end method key offered received wire_received status outcome if_match etag

- seq: the request's number, given when its head was read.
- ns_begin, ns_end: CLOCK_MONOTONIC, at the head and at the answer's end.
- key: the object key (the path after /BUCKET/, %-decoded, no query);
  `-` for a request on the bucket itself (a listing).
- offered: the object's length as the request declares it,
  `x-amz-decoded-content-length` where the body is aws-chunked, else
  `Content-Length`; for a chunked body that declares none, the bytes
  received. The unit of U (#295: "the bytes offered").
- received: the object's bytes the proxy read from the client before
  the request ended, aws-chunked framing taken off. Less than offered
  only where the request was aborted.
- wire_received: the body's bytes on the wire, every framing included.
- status: the answer's HTTP status, `-` where none came.
- outcome: `ok` (2xx), `refused` (any other answer), `aborted` (the
  client or MinIO closed the connection mid-request), `unsupported` (a
  request the proxy cannot carry, answered 502: the rig's error).
- if_match: the request's If-Match, `*none*` for If-None-Match: *, `-`.
- etag: the answer's ETag on an `ok` PUT or GET of the refs key, else `-`.

The body of every PUT of the refs key, `ok` or not, is kept as
DIR/refs-bodies/SEQ.bin, as received (aws-chunked framing taken off); a
body cut short also gets DIR/refs-bodies/SEQ.incomplete. At SIGTERM (or
SIGINT) the proxy appends `total PUTS OFFERED RECEIVED WIRE` over the PUT
lines and ends with 0.

Faults, for the control ctl_lost only (plan §8): once the file FILE
exists, the segment PUTs (keys with /seg/) are counted from 1. The Nth
(`--abort-put N`) is forwarded up to half of its body and then both
connections are closed; the Mth (`--refuse-put M`) is read whole and
answered 503 SlowDown without being forwarded. Both are logged as they
happened, and the SDK tries the key again.

Supported: HTTP/1.1 with keep-alive (the client's; each request goes to
MinIO on a connection of its own), Content-Length, Transfer-Encoding:
chunked, aws-chunked bodies (signed or unsigned, with trailers), and
Expect: 100-continue. Anything else is answered 502 and logged
`unsupported`. Exit 2 on a usage error or a port that cannot be bound.
"""
import argparse
import os
import signal
import socket
import sys
import threading
import time
import urllib.parse

HEAD_LIMIT = 64 << 10
IO_TIMEOUT = 300
SLOW_DOWN = (b'<?xml version="1.0" encoding="UTF-8"?>\n<Error><Code>SlowDown</Code>'
             b'<Message>Please reduce your request rate.</Message></Error>')


class Unsupported(Exception):
    """A request the proxy cannot carry."""


class Closed(Exception):
    """A peer closed its connection mid-message."""


def read_head(f):
    """Read an HTTP head (start line and headers) -> (start line, [(name, value)], raw bytes); None at EOF before it."""
    raw = bytearray()
    lines = []
    while True:
        line = f.readline(HEAD_LIMIT)
        if not line:
            if raw:
                raise Closed('the head was cut short')
            return None
        raw += line
        if len(raw) > HEAD_LIMIT:
            raise Unsupported('a head over 64 KiB')
        if line in (b'\r\n', b'\n'):
            if not lines:
                continue                # a blank line before a request is allowed
            break
        lines.append(line.rstrip(b'\r\n').decode('latin-1'))
    start = lines[0]
    headers = []
    for h in lines[1:]:
        if ':' not in h or h[:1] in (' ', '\t'):
            raise Unsupported(f'a header line the proxy cannot read: {h[:80]}')
        n, v = h.split(':', 1)
        headers.append((n.strip(), v.strip()))
    return start, headers, bytes(raw)


def header(headers, name):
    """The last value of a header, or None."""
    got = None
    for n, v in headers:
        if n.lower() == name.lower():
            got = v
    return got


class AwsChunks:
    """An incremental decoder of aws-chunked framing: feed it the transport's body, it counts the object's bytes."""

    def __init__(self, keep=False):
        self.state = 'size'
        self.line = bytearray()
        self.left = 0
        self.decoded = 0
        self.kept = bytearray() if keep else None
        self.done = False

    def feed(self, data):
        i = 0
        n = len(data)
        while i < n:
            if self.state == 'data':
                k = min(self.left, n - i)
                if self.kept is not None:
                    self.kept += data[i:i + k]
                self.decoded += k
                self.left -= k
                i += k
                if self.left == 0:
                    self.state = 'crlf'
                continue
            j = data.find(b'\n', i)
            if j < 0:
                self.line += data[i:]
                if len(self.line) > 8192:
                    raise Unsupported('an aws-chunked line over 8 KiB')
                return
            self.line += data[i:j + 1]
            i = j + 1
            line = bytes(self.line).rstrip(b'\r\n')
            self.line = bytearray()
            if self.state == 'size':
                try:
                    size = int(line.split(b';', 1)[0].strip(), 16)
                except ValueError:
                    raise Unsupported(f'an aws-chunked size line the proxy cannot read: {line[:80]!r}')
                if size == 0:
                    self.state = 'trailer'
                else:
                    self.left = size
                    self.state = 'data'
            elif self.state == 'crlf':
                if line:
                    raise Unsupported('aws-chunked data not followed by CRLF')
                self.state = 'size'
            elif self.state == 'trailer':
                if not line:
                    self.state = 'end'
                    self.done = True
            elif self.state == 'end':
                raise Unsupported('bytes after the aws-chunked body')


def is_aws_chunked(headers):
    enc = (header(headers, 'Content-Encoding') or '').lower()
    sha = (header(headers, 'x-amz-content-sha256') or '').upper()
    return 'aws-chunked' in enc or sha.startswith('STREAMING-')


class Proxy:
    """The proxy: start() binds and serves in threads, stop() closes and writes the total line."""

    def __init__(self, listen, upstream, bucket, refs_key, out, arm=None, abort_put=0, refuse_put=0):
        self.listen = listen
        self.upstream = upstream
        self.bucket = bucket
        self.refs_key = refs_key
        self.out = out
        self.arm = arm
        self.abort_put = abort_put
        self.refuse_put = refuse_put
        self.lock = threading.Lock()
        self.seq = 0
        self.armed_segs = 0
        self.totals = [0, 0, 0, 0]
        self.sock = None
        self.stopping = False
        os.makedirs(os.path.join(out, 'refs-bodies'), exist_ok=True)
        self.log = open(os.path.join(out, 'put-log.tsv'), 'a', buffering=1)
        self.errlog = open(os.path.join(out, 'put-count.log'), 'a', buffering=1)

    # ------------------------------------------------------------ plumbing
    def start(self):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.sock.bind(self.listen)
        self.sock.listen(128)
        self.port = self.sock.getsockname()[1]
        t = threading.Thread(target=self.accept_loop, daemon=True)
        t.start()
        return self.port

    def accept_loop(self):
        while not self.stopping:
            try:
                c, _ = self.sock.accept()
            except OSError:
                return
            threading.Thread(target=self.connection, args=(c,), daemon=True).start()

    def stop(self):
        self.stopping = True
        try:
            self.sock.close()
        except OSError:
            pass
        with self.lock:
            p, o, r, w = self.totals
            self.log.write(f'total\t{p}\t{o}\t{r}\t{w}\n')
            self.log.flush()

    def note(self, msg):
        with self.lock:
            self.errlog.write(f'{time.monotonic_ns()}\t{msg}\n')

    def next_seq(self):
        with self.lock:
            self.seq += 1
            return self.seq

    def fault_for(self, method, key):
        """The fault armed for this request: 'abort', 'refuse' or None."""
        if method != 'PUT' or '/seg/' not in key or not self.arm or not os.path.exists(self.arm):
            return None
        with self.lock:
            self.armed_segs += 1
            n = self.armed_segs
        if n == self.abort_put:
            return 'abort'
        if n == self.refuse_put:
            return 'refuse'
        return None

    def write_line(self, r):
        cols = [r['seq'], r['ns_begin'], r['ns_end'], r['method'], r['key'], r['offered'], r['received'],
                r['wire'], r['status'], r['outcome'], r['if_match'], r['etag']]
        with self.lock:
            self.log.write('\t'.join(str(c) for c in cols) + '\n')
            if r['method'] == 'PUT':
                self.totals[0] += 1
                self.totals[1] += r['offered']
                self.totals[2] += r['received']
                self.totals[3] += r['wire']

    def key_of(self, target):
        path = urllib.parse.urlsplit(target).path
        path = urllib.parse.unquote(path)
        pre = f'/{self.bucket}/'
        if path.startswith(pre) and len(path) > len(pre):
            return path[len(pre):]
        return '-'

    # ---------------------------------------------------------- one client
    def connection(self, client):
        client.settimeout(IO_TIMEOUT)
        cf = client.makefile('rb')
        up = None
        uf = None
        try:
            while True:
                try:
                    got = read_head(cf)
                except Closed:
                    return
                except Unsupported as e:
                    self.unsupported(client, None, str(e))
                    return
                except OSError:
                    return
                if got is None:
                    return
                # A new upstream connection for each request, closed after
                # its answer: MinIO closes a connection left idle, and a
                # request sent into one it closed is lost mid-way, which
                # the SDK would retry (a PUT the proxy itself added to U).
                keep, up, uf = self.request(client, cf, None, None, got)
                for x in (uf, up):
                    if x is not None:
                        try:
                            x.close()
                        except OSError:
                            pass
                up = uf = None
                if not keep:
                    return
        finally:
            for s in (client, up):
                if s is not None:
                    try:
                        s.close()
                    except OSError:
                        pass

    def unsupported(self, client, r, why):
        self.note(f'unsupported: {why}')
        if r is not None:
            r.update(ns_end=time.monotonic_ns(), status=502, outcome='unsupported')
            self.write_line(r)
        body = f'unsupported by the counting proxy: {why}\n'.encode()
        try:
            client.sendall(b'HTTP/1.1 502 Bad Gateway\r\nContent-Length: %d\r\nConnection: close\r\n\r\n'
                           % len(body) + body)
        except OSError:
            pass

    def request(self, client, cf, up, uf, got):
        """One request -> (keep the connection, upstream socket, its file)."""
        start, headers, raw = got
        seq = self.next_seq()
        parts = start.split(' ')
        method, target, version = (parts + ['', '', ''])[:3] if len(parts) == 3 else ('?', '?', '?')
        key = self.key_of(target) if len(parts) == 3 else '-'
        im = header(headers, 'If-Match')
        inm = header(headers, 'If-None-Match')
        r = {'seq': seq, 'ns_begin': time.monotonic_ns(), 'ns_end': 0, 'method': method, 'key': key,
             'offered': 0, 'received': 0, 'wire': 0, 'status': '-', 'outcome': 'aborted',
             'if_match': im if im is not None else ('*none*' if inm == '*' else '-'), 'etag': '-'}
        if len(parts) != 3 or version != 'HTTP/1.1':
            self.unsupported(client, r, f'start line {start[:80]!r}')
            return False, up, uf
        te = header(headers, 'Transfer-Encoding')
        cl = header(headers, 'Content-Length')
        if te is not None and te.lower() != 'chunked':
            self.unsupported(client, r, f'Transfer-Encoding {te}')
            return False, up, uf
        if method in ('CONNECT',) or header(headers, 'Upgrade'):
            self.unsupported(client, r, f'{method} with Upgrade or CONNECT')
            return False, up, uf
        chunked = te is not None
        try:
            length = int(cl) if (cl is not None and not chunked) else 0
        except ValueError:
            self.unsupported(client, r, f'Content-Length {cl}')
            return False, up, uf
        aws = is_aws_chunked(headers)
        dec = header(headers, 'x-amz-decoded-content-length')
        if aws:
            try:
                r['offered'] = int(dec) if dec is not None else -1
            except ValueError:
                self.unsupported(client, r, f'x-amz-decoded-content-length {dec}')
                return False, up, uf
        else:
            r['offered'] = length if not chunked else -1
        expect = (header(headers, 'Expect') or '').lower() == '100-continue'
        close_after = (header(headers, 'Connection') or '').lower() == 'close'
        refs = method == 'PUT' and key == self.refs_key
        fault = self.fault_for(method, key)
        body = Body(cf, chunked, length, aws, keep=refs)

        if fault == 'refuse':
            try:
                if expect:
                    client.sendall(b'HTTP/1.1 100 Continue\r\n\r\n')
                body.pump(None)
            except (Closed, OSError):
                return self.end_aborted(r, body, refs, client, None)
            except Unsupported as e:
                self.unsupported(client, r, str(e))
                return False, up, uf
            self.account(r, body)
            r.update(status=503, outcome='refused', ns_end=time.monotonic_ns())
            self.keep_refs(r, body, refs)
            self.write_line(r)
            self.note(f'refused segment PUT seq {seq} {key}')
            client.sendall(b'HTTP/1.1 503 Slow Down\r\nContent-Type: application/xml\r\nContent-Length: %d\r\n'
                           b'Retry-After: 1\r\n\r\n' % len(SLOW_DOWN) + SLOW_DOWN)
            return not close_after, up, uf

        if up is None:
            try:
                up = socket.create_connection(self.upstream, timeout=IO_TIMEOUT)
            except OSError as e:
                self.note(f'seq {seq}: the upstream did not answer: {e}')
                r.update(ns_end=time.monotonic_ns(), status=502, outcome='refused')
                self.write_line(r)
                client.sendall(b'HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
                return False, None, None
            uf = up.makefile('rb')
        try:
            up.sendall(raw)
            if expect:
                st, rh, rraw = self.read_answer_head(uf)
                if st == 100:
                    client.sendall(rraw)
                else:
                    # A final answer before the body: relayed, and the
                    # connections closed, since the body's state is unknown.
                    keep = self.relay_answer(client, uf, method, st, rh, rraw, r, refs)
                    self.account(r, body)
                    r['ns_end'] = time.monotonic_ns()
                    self.write_line(r)
                    return False, up, uf
            limit = None
            if fault == 'abort':
                limit = (r['offered'] // 2) if r['offered'] > 0 else 1
            body.pump(up, stop_at=limit)
            if body.stopped:
                self.note(f'aborted segment PUT seq {seq} {key} after {body.received()} of {r["offered"]} bytes')
                return self.end_aborted(r, body, refs, client, up)
        except (Closed, OSError) as e:
            self.note(f'seq {seq}: aborted in the request: {e}')
            return self.end_aborted(r, body, refs, client, up)
        except Unsupported as e:
            self.unsupported(client, r, str(e))
            return False, up, uf
        self.account(r, body)
        self.keep_refs(r, body, refs)
        try:
            while True:
                st, rh, rraw = self.read_answer_head(uf)
                if 100 <= st < 200:
                    if st != 100:
                        client.sendall(rraw)
                    continue
                break
            keep = self.relay_answer(client, uf, method, st, rh, rraw, r, refs)
        except (Closed, OSError) as e:
            self.note(f'seq {seq}: aborted in the answer: {e}')
            r['ns_end'] = time.monotonic_ns()
            r['outcome'] = 'aborted'
            self.write_line(r)
            return False, up, uf
        r['ns_end'] = time.monotonic_ns()
        self.write_line(r)
        return keep and not close_after, up, uf

    def account(self, r, body):
        r['received'] = body.received()
        r['wire'] = body.wire
        if r['offered'] < 0:
            r['offered'] = r['received']

    def keep_refs(self, r, body, refs):
        if not refs:
            return
        d = os.path.join(self.out, 'refs-bodies')
        with open(os.path.join(d, f"{r['seq']}.bin"), 'wb') as f:
            f.write(body.kept())
        if r['received'] < r['offered']:
            open(os.path.join(d, f"{r['seq']}.incomplete"), 'wb').close()

    def end_aborted(self, r, body, refs, client, up):
        self.account(r, body)
        r.update(ns_end=time.monotonic_ns(), outcome='aborted')
        self.keep_refs(r, body, refs)
        self.write_line(r)
        for s in (client, up):
            if s is not None:
                try:
                    s.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
        return False, up, None

    def read_answer_head(self, uf):
        got = read_head(uf)
        if got is None:
            raise Closed('the upstream closed before its answer')
        start, rh, rraw = got
        try:
            st = int(start.split(' ')[1])
        except (IndexError, ValueError):
            raise Unsupported(f'an answer the proxy cannot read: {start[:80]!r}')
        return st, rh, rraw

    def relay_answer(self, client, uf, method, st, rh, rraw, r, refs):
        """Send the answer's head and body to the client -> whether the connection can be kept."""
        client.sendall(rraw)
        te = header(rh, 'Transfer-Encoding')
        cl = header(rh, 'Content-Length')
        keep = (header(rh, 'Connection') or '').lower() != 'close'
        if method == 'HEAD' or st in (204, 304):
            pass
        elif te is not None and te.lower() == 'chunked':
            Body(uf, True, 0, False).pump(client)
        elif cl is not None:
            Body(uf, False, int(cl), False).pump(client)
        else:
            while True:
                b = uf.read1(65536)
                if not b:
                    break
                client.sendall(b)
            keep = False
        r['status'] = st
        r['outcome'] = 'ok' if 200 <= st < 300 else 'refused'
        if r['outcome'] == 'ok' and r['key'] == self.refs_key and method in ('PUT', 'GET'):
            r['etag'] = header(rh, 'ETag') or '-'
        return keep


class Body:
    """A request's or an answer's body, read by its framing and forwarded raw."""

    def __init__(self, f, chunked, length, aws, keep=False):
        self.f = f
        self.chunked = chunked
        self.length = length
        self.wire = 0
        self.plain = 0
        self.aws = AwsChunks(keep) if aws else None
        self.keep = bytearray() if (keep and not aws) else None
        self.stopped = False

    def received(self):
        return self.aws.decoded if self.aws is not None else self.plain

    def kept(self):
        if self.aws is not None:
            return bytes(self.aws.kept or b'')
        return bytes(self.keep or b'')

    def _raw(self, data, dst):
        self.wire += len(data)
        if dst is not None:
            dst.sendall(data)

    def _payload(self, data):
        if self.aws is not None:
            self.aws.feed(data)
        else:
            self.plain += len(data)
            if self.keep is not None:
                self.keep += data

    def _line(self):
        line = self.f.readline(8192)
        if not line or not line.endswith(b'\n'):
            raise Closed('a chunk line was cut short')
        return line

    def pump(self, dst, stop_at=None):
        """Read the whole body, forward it to dst (None: nowhere); with stop_at, stop once the object's
        bytes received reach it (self.stopped)."""
        if not self.chunked:
            left = self.length
            while left > 0:
                want = min(left, 65536)
                if stop_at is not None:
                    want = max(1, min(want, self._room(stop_at)))
                b = self.f.read1(want)
                if not b:
                    raise Closed('the body was cut short')
                left -= len(b)
                self._raw(b, dst)
                self._payload(b)
                if stop_at is not None and self.received() >= stop_at:
                    self.stopped = True
                    return
            return
        while True:
            line = self._line()
            self._raw(line, dst)
            try:
                size = int(line.split(b';', 1)[0].strip(), 16)
            except ValueError:
                raise Unsupported(f'a chunk size line the proxy cannot read: {line[:80]!r}')
            if size == 0:
                while True:
                    t = self._line()
                    self._raw(t, dst)
                    if t in (b'\r\n', b'\n'):
                        return
            left = size
            while left > 0:
                want = min(left, 65536)
                if stop_at is not None:
                    want = max(1, min(want, self._room(stop_at)))
                b = self.f.read1(want)
                if not b:
                    raise Closed('a chunk was cut short')
                left -= len(b)
                self._raw(b, dst)
                self._payload(b)
                if stop_at is not None and self.received() >= stop_at:
                    self.stopped = True
                    return
            crlf = self._line()
            self._raw(crlf, dst)

    def _room(self, stop_at):
        """How many more transport bytes to read so as not to pass stop_at by much (exact for a plain body)."""
        if self.aws is None:
            return stop_at - self.plain
        if self.aws.state == 'data':
            return min(self.aws.left, stop_at - self.aws.decoded)
        return 1


def hostport(s):
    h, p = s.rsplit(':', 1)
    return h, int(p)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--listen', required=True)
    ap.add_argument('--upstream', required=True)
    ap.add_argument('--bucket', required=True)
    ap.add_argument('--refs-key', required=True)
    ap.add_argument('--out', required=True)
    ap.add_argument('--arm')
    ap.add_argument('--abort-put', type=int, default=0)
    ap.add_argument('--refuse-put', type=int, default=0)
    try:
        a = ap.parse_args(argv)
        listen, upstream = hostport(a.listen), hostport(a.upstream)
    except (SystemExit, ValueError):
        return 2
    if (a.abort_put or a.refuse_put) and not a.arm:
        print('put_count.py: --abort-put and --refuse-put need --arm', file=sys.stderr)
        return 2
    if a.abort_put and a.abort_put == a.refuse_put:
        print('put_count.py: --abort-put and --refuse-put name one PUT', file=sys.stderr)
        return 2
    p = Proxy(listen, upstream, a.bucket, a.refs_key, a.out, a.arm, a.abort_put, a.refuse_put)
    try:
        port = p.start()
    except OSError as e:
        print(f'put_count.py: cannot listen on {a.listen}: {e}', file=sys.stderr)
        return 2
    done = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: done.set())
    signal.signal(signal.SIGINT, lambda *_: done.set())
    print(f'listening {port}', flush=True)
    while not done.wait(1):
        pass
    p.stop()
    return 0


if __name__ == '__main__':
    sys.exit(main())
