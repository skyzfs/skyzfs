#!/usr/bin/env python3
"""Tests of put_count.py, the efficiency harness's counting proxy (plan §3, step 3), against a fake upstream.

Each test sends raw HTTP through the proxy to a fake MinIO written here
(its own parser, not the proxy's), and holds the proxy's log line, what
the upstream received, and what the client got back.
"""
import hashlib
import os
import socket
import sys
import tempfile
import threading
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import put_count  # noqa: E402

BUCKET = 'bkt'
REFS = 'skynbd/v1/vol/refs'
SEG = 'skynbd/v1/vol/seg/01J'


def recv_head(f):
    raw = b''
    while not raw.endswith(b'\r\n\r\n'):
        line = f.readline()
        if not line:
            return None
        raw += line
    return raw


def headers_of(raw):
    out = {}
    for line in raw.decode('latin-1').split('\r\n')[1:]:
        if ':' in line:
            n, v = line.split(':', 1)
            out[n.strip().lower()] = v.strip()
    return out


def dechunk(f):
    """Read a Transfer-Encoding: chunked body -> (raw, payload)."""
    raw, data = b'', b''
    while True:
        line = f.readline()
        raw += line
        n = int(line.split(b';')[0], 16)
        if n == 0:
            while True:
                t = f.readline()
                raw += t
                if t == b'\r\n':
                    return raw, data
        d = f.read(n)
        raw += d + f.read(2)
        data += d


def aws_decode(b):
    """Decode aws-chunked framing (independent of the proxy's decoder)."""
    out, i = b'', 0
    while True:
        j = b.index(b'\r\n', i)
        n = int(b[i:j].split(b';')[0], 16)
        i = j + 2
        if n == 0:
            return out
        out += b[i:i + n]
        i += n + 2


def aws_frame(data, sizes, signed=True, trailer=None):
    out, i = b'', 0
    for s in sizes:
        part = data[i:i + s]
        i += s
        out += b'%x' % len(part) + (b';chunk-signature=' + b'a' * 64 if signed else b'') + b'\r\n' + part + b'\r\n'
    out += b'0' + (b';chunk-signature=' + b'b' * 64 if signed else b'') + b'\r\n'
    if trailer:
        out += trailer + b'\r\n'
    return out + b'\r\n'


class Upstream:
    """A fake MinIO: records each request (head, raw body) and answers by a rule."""

    def __init__(self):
        self.sock = socket.socket()
        self.sock.bind(('127.0.0.1', 0))
        self.sock.listen(16)
        self.port = self.sock.getsockname()[1]
        self.requests = []
        self.accepts = 0
        self.status = {}            # key -> status to answer
        self.early = {}             # key -> status to answer before a 100-continue body
        self.chunked_answer = False
        self.close_after_answer = False   # as MinIO closes a connection left idle
        self.lock = threading.Lock()
        threading.Thread(target=self.loop, daemon=True).start()

    def loop(self):
        while True:
            try:
                c, _ = self.sock.accept()
            except OSError:
                return
            with self.lock:
                self.accepts += 1
            threading.Thread(target=self.serve, args=(c,), daemon=True).start()

    def serve(self, c):
        f = c.makefile('rb')
        try:
            while True:
                head = recv_head(f)
                if head is None:
                    return
                h = headers_of(head)
                path = head.split(b' ')[1].decode()
                key = path.split('?')[0][len(f'/{BUCKET}/'):]
                if h.get('expect', '').lower() == '100-continue':
                    if key in self.early:
                        c.sendall(b'HTTP/1.1 %d No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n'
                                  % self.early[key])
                        return
                    c.sendall(b'HTTP/1.1 100 Continue\r\n\r\n')
                rec = {'head': head, 'headers': h, 'key': key, 'body': b'', 'complete': False}
                with self.lock:
                    self.requests.append(rec)
                if h.get('transfer-encoding', '').lower() == 'chunked':
                    raw, data = dechunk(f)
                    rec['body'] = raw
                    payload = data
                else:
                    n = int(h.get('content-length', '0'))
                    rec['body'] = f.read(n)
                    if len(rec['body']) < n:
                        return
                    payload = rec['body']
                rec['complete'] = True
                if 'aws-chunked' in h.get('content-encoding', '') or \
                        h.get('x-amz-content-sha256', '').startswith('STREAMING-'):
                    payload = aws_decode(payload)
                rec['payload'] = payload
                st = self.status.get(key, 200)
                etag = '"%s"' % hashlib.md5(payload).hexdigest()
                body = b'hello' if head.startswith(b'GET') else b''
                if self.chunked_answer and body:
                    c.sendall(b'HTTP/1.1 %d X\r\nETag: %s\r\nTransfer-Encoding: chunked\r\n\r\n'
                              % (st, etag.encode()) + b'2\r\nhe\r\n3\r\nllo\r\n0\r\n\r\n')
                else:
                    c.sendall(b'HTTP/1.1 %d X\r\nETag: %s\r\nContent-Length: %d\r\n\r\n'
                              % (st, etag.encode(), len(body)) + body)
                if self.close_after_answer:
                    return
        except OSError:
            return
        finally:
            c.close()


def answer(f):
    """Read one answer -> (status, headers, body)."""
    head = recv_head(f)
    if head is None:
        return None, {}, b''
    h = headers_of(head)
    st = int(head.split(b' ')[1])
    if st == 100:
        return st, h, b''
    if h.get('transfer-encoding') == 'chunked':
        return st, h, dechunk(f)[1]
    return st, h, f.read(int(h.get('content-length', '0')))


class Base(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.up = Upstream()
        self.arm = os.path.join(self.dir, 'arm')
        self.proxy = put_count.Proxy(('127.0.0.1', 0), ('127.0.0.1', self.up.port), BUCKET, REFS, self.dir,
                                     arm=self.arm, abort_put=getattr(self, 'ABORT', 0),
                                     refuse_put=getattr(self, 'REFUSE', 0))
        self.port = self.proxy.start()

    def tearDown(self):
        self.proxy.stopping = True
        self.proxy.sock.close()

    def connect(self):
        c = socket.create_connection(('127.0.0.1', self.port), timeout=10)
        return c, c.makefile('rb')

    def put(self, key, body, extra=b'', c=None):
        own = c is None
        if own:
            c, f = self.connect()
        else:
            c, f = c
        c.sendall(b'PUT /%s/%s HTTP/1.1\r\nHost: 10.0.0.9:9100\r\nContent-Length: %d\r\n%s\r\n'
                  % (BUCKET.encode(), key.encode(), len(body), extra) + body)
        got = answer(f)
        if own:
            c.close()
        return got

    def lines(self, n=None, timeout=5):
        end = time.time() + timeout
        while True:
            with open(os.path.join(self.dir, 'put-log.tsv')) as f:
                ls = [ln.rstrip('\n').split('\t') for ln in f if ln.strip()]
            if n is None or len(ls) >= n or time.time() > end:
                return sorted(ls, key=lambda x: (x[0] == 'total', int(x[0]) if x[0].isdigit() else 0))
            time.sleep(0.02)

    def col(self, line):
        names = ['seq', 'ns_begin', 'ns_end', 'method', 'key', 'offered', 'received', 'wire', 'status',
                 'outcome', 'if_match', 'etag']
        return dict(zip(names, line))


class TestPlain(Base):
    def test_a_plain_put_is_forwarded_unchanged_and_counted(self):
        st, _, _ = self.put(SEG, b'x' * 1000)
        self.assertEqual(st, 200)
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['method'], r['key'], r['offered'], r['received'], r['wire'], r['status'], r['outcome']),
                         ('PUT', SEG, '1000', '1000', '1000', '200', 'ok'))
        self.assertEqual(r['etag'], '-')               # not the refs key
        rec = self.up.requests[0]
        self.assertEqual(rec['body'], b'x' * 1000)
        self.assertEqual(rec['headers']['host'], '10.0.0.9:9100')   # Host kept, as SigV4 signed it
        self.assertLessEqual(int(r['ns_begin']), int(r['ns_end']))

    def test_the_head_reaches_the_upstream_byte_for_byte(self):
        c, f = self.connect()
        head = (b'PUT /bkt/' + SEG.encode() + b'?x-id=PutObject HTTP/1.1\r\nHost: h:1\r\nX-Amz-Date: 1\r\n'
                b'authorization: AWS4 sig\r\nContent-Length: 3\r\n\r\n')
        c.sendall(head + b'abc')
        self.assertEqual(answer(f)[0], 200)
        c.close()
        self.assertEqual(self.up.requests[0]['head'], head)
        self.assertEqual(self.col(self.lines(1)[0])['key'], SEG)     # the query is not the key

    def test_an_aws_chunked_body_is_counted_in_decoded_bytes(self):
        data = os.urandom(70000)
        framed = aws_frame(data, [65536, 4464])
        extra = (b'Content-Encoding: aws-chunked\r\nx-amz-content-sha256: STREAMING-AWS4-HMAC-SHA256-PAYLOAD\r\n'
                 b'x-amz-decoded-content-length: 70000\r\n')
        self.assertEqual(self.put(SEG, framed, extra)[0], 200)
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['offered'], r['received'], r['wire']), ('70000', '70000', str(len(framed))))
        self.assertEqual(self.up.requests[0]['body'], framed)
        self.assertEqual(self.up.requests[0]['payload'], data)

    def test_an_unsigned_aws_chunked_body_with_a_trailer(self):
        data = b'y' * 5000
        framed = aws_frame(data, [4096, 904], signed=False, trailer=b'x-amz-checksum-crc32:AAAAAA==')
        extra = (b'Content-Encoding: aws-chunked\r\nx-amz-content-sha256: STREAMING-UNSIGNED-PAYLOAD-TRAILER\r\n'
                 b'x-amz-decoded-content-length: 5000\r\nx-amz-trailer: x-amz-checksum-crc32\r\n')
        self.assertEqual(self.put(SEG, framed, extra)[0], 200)
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['offered'], r['received'], r['wire']), ('5000', '5000', str(len(framed))))

    def test_a_chunked_body(self):
        c, f = self.connect()
        body = b'4\r\nabcd\r\n3;ext=1\r\nefg\r\n0\r\nx-t: 1\r\n\r\n'
        c.sendall(b'PUT /bkt/' + SEG.encode() + b' HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n' + body)
        self.assertEqual(answer(f)[0], 200)
        c.close()
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['offered'], r['received'], r['wire']), ('7', '7', str(len(body))))
        self.assertEqual(self.up.requests[0]['body'], body)

    def test_aws_chunked_inside_a_chunked_transport(self):
        data = b'z' * 3000
        framed = aws_frame(data, [1000, 2000])
        te = b''.join(b'%x\r\n' % len(p) + p + b'\r\n' for p in (framed[:500], framed[500:])) + b'0\r\n\r\n'
        c, f = self.connect()
        c.sendall(b'PUT /bkt/' + SEG.encode() + b' HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n'
                  b'Content-Encoding: aws-chunked\r\nx-amz-decoded-content-length: 3000\r\n\r\n' + te)
        self.assertEqual(answer(f)[0], 200)
        c.close()
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['offered'], r['received'], r['wire']), ('3000', '3000', str(len(te))))

    def test_keep_alive_carries_several_requests_on_one_connection(self):
        c = self.connect()
        for k in range(3):
            self.assertEqual(self.put(f'{SEG}{k}', b'a' * (k + 1), c=c)[0], 200)
        c[0].sendall(b'GET /bkt/x HTTP/1.1\r\nHost: h\r\n\r\n')
        st, _, body = answer(c[1])
        self.assertEqual((st, body), (200, b'hello'))
        c[0].close()
        ls = self.lines(4)
        self.assertEqual([self.col(x)['method'] for x in ls], ['PUT', 'PUT', 'PUT', 'GET'])
        self.assertEqual([self.col(x)['seq'] for x in ls], ['1', '2', '3', '4'])
        # One upstream connection per request: never one MinIO may have
        # closed while it was idle.
        self.assertEqual(self.up.accepts, 4)

    def test_an_upstream_that_closed_its_idle_connection_costs_no_request(self):
        # MinIO closes a connection left idle; the proxy must not send the
        # client's next request into it (runs 49534213174, 49534224135:
        # broken pipes and answers that never came, retried by the SDK).
        self.up.close_after_answer = True
        c = self.connect()
        for k in range(3):
            self.assertEqual(self.put(f'{SEG}{k}', os.urandom(300000), c=c)[0], 200)
            time.sleep(0.05)
        c[0].sendall(b'GET /bkt/x HTTP/1.1\r\nHost: h\r\n\r\n')
        self.assertEqual(answer(c[1])[0], 200)
        c[0].close()
        self.assertEqual([self.col(x)['outcome'] for x in self.lines(4)], ['ok'] * 4)
        with open(os.path.join(self.dir, 'put-count.log')) as f:
            self.assertEqual(f.read(), '')

    def test_a_chunked_answer_is_relayed(self):
        self.up.chunked_answer = True
        c, f = self.connect()
        c.sendall(b'GET /bkt/x HTTP/1.1\r\nHost: h\r\n\r\n')
        self.assertEqual(answer(f)[2], b'hello')
        c.sendall(b'GET /bkt/y HTTP/1.1\r\nHost: h\r\n\r\n')
        self.assertEqual(answer(f)[2], b'hello')
        c.close()
        self.assertEqual(len(self.lines(2)), 2)

    def test_expect_100_continue(self):
        c, f = self.connect()
        c.sendall(b'PUT /bkt/' + SEG.encode() + b' HTTP/1.1\r\nHost: h\r\nExpect: 100-continue\r\n'
                  b'Content-Length: 4\r\n\r\n')
        self.assertEqual(answer(f)[0], 100)
        c.sendall(b'wxyz')
        self.assertEqual(answer(f)[0], 200)
        c.close()
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['received'], r['outcome']), ('4', 'ok'))
        self.assertEqual(self.up.requests[0]['body'], b'wxyz')

    def test_expect_answered_before_the_body(self):
        self.up.early[SEG] = 403
        c, f = self.connect()
        c.sendall(b'PUT /bkt/' + SEG.encode() + b' HTTP/1.1\r\nHost: h\r\nExpect: 100-continue\r\n'
                  b'Content-Length: 4\r\n\r\n')
        self.assertEqual(answer(f)[0], 403)
        c.close()
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['offered'], r['received'], r['status'], r['outcome']), ('4', '0', '403', 'refused'))

    def test_a_client_that_aborts_mid_body(self):
        c, f = self.connect()
        c.sendall(b'PUT /bkt/' + SEG.encode() + b' HTTP/1.1\r\nHost: h\r\nContent-Length: 1000\r\n\r\n' + b'q' * 400)
        time.sleep(0.2)
        c.shutdown(socket.SHUT_RDWR)    # the file from makefile() keeps the socket open past close()
        c.close()
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['offered'], r['received'], r['status'], r['outcome']), ('1000', '400', '-', 'aborted'))

    def test_an_upstream_500_is_refused(self):
        self.up.status[SEG] = 500
        self.assertEqual(self.put(SEG, b'abc')[0], 500)
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['status'], r['outcome'], r['received']), ('500', 'refused', '3'))

    def test_the_refs_bodies_if_match_and_etag(self):
        body = b'SREF' + os.urandom(100)
        self.assertEqual(self.put(REFS, body, b'If-None-Match: *\r\n')[0], 200)
        self.assertEqual(self.put(REFS, body + b'2', b'If-Match: "abc"\r\n')[0], 200)
        self.up.status[REFS] = 412
        self.assertEqual(self.put(REFS, b'lost', b'If-Match: "old"\r\n')[0], 412)
        del self.up.status[REFS]
        self.assertEqual(self.put(SEG, b'seg', b'If-Match: "s"\r\n')[0], 200)
        c, f = self.connect()
        c.sendall(b'GET /bkt/' + REFS.encode() + b' HTTP/1.1\r\nHost: h\r\n\r\n')
        answer(f)
        c.close()
        ls = [self.col(x) for x in self.lines(5)]
        md5 = '"%s"' % hashlib.md5(body).hexdigest()
        self.assertEqual((ls[0]['if_match'], ls[0]['etag']), ('*none*', md5))
        self.assertEqual((ls[1]['if_match'], ls[1]['etag']), ('"abc"', '"%s"' % hashlib.md5(body + b'2').hexdigest()))
        self.assertEqual((ls[2]['if_match'], ls[2]['etag'], ls[2]['outcome']), ('"old"', '-', 'refused'))
        self.assertEqual((ls[3]['if_match'], ls[3]['etag']), ('"s"', '-'))
        self.assertEqual((ls[4]['method'], ls[4]['etag']), ('GET', '"%s"' % hashlib.md5(b'').hexdigest()))
        bodies = os.path.join(self.dir, 'refs-bodies')
        self.assertEqual(sorted(os.listdir(bodies)), ['1.bin', '2.bin', '3.bin'])
        with open(os.path.join(bodies, '1.bin'), 'rb') as fh:
            self.assertEqual(fh.read(), body)
        with open(os.path.join(bodies, '3.bin'), 'rb') as fh:
            self.assertEqual(fh.read(), b'lost')

    def test_an_aborted_refs_put_is_kept_and_marked_incomplete(self):
        c, f = self.connect()
        c.sendall(b'PUT /bkt/' + REFS.encode() + b' HTTP/1.1\r\nHost: h\r\nContent-Length: 100\r\n\r\n' + b'r' * 30)
        time.sleep(0.2)
        c.shutdown(socket.SHUT_RDWR)    # the file from makefile() keeps the socket open past close()
        c.close()
        self.lines(1)
        bodies = os.path.join(self.dir, 'refs-bodies')
        self.assertEqual(sorted(os.listdir(bodies)), ['1.bin', '1.incomplete'])

    def test_an_unsupported_request_is_answered_502_and_logged(self):
        c, f = self.connect()
        c.sendall(b'PUT /bkt/k HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: gzip\r\n\r\n')
        self.assertEqual(answer(f)[0], 502)
        c.close()
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['status'], r['outcome']), ('502', 'unsupported'))
        c, f = self.connect()
        c.sendall(b'GET /bkt/k HTTP/1.0\r\n\r\n')
        self.assertEqual(answer(f)[0], 502)
        c.close()

    def test_the_total_line_sums_the_puts(self):
        self.put(SEG, b'a' * 10)
        self.put(REFS, b'b' * 20)
        c, f = self.connect()
        c.sendall(b'GET /bkt/x HTTP/1.1\r\nHost: h\r\n\r\n')
        answer(f)
        c.close()
        self.lines(3)
        self.proxy.stop()
        ls = self.lines()
        self.assertEqual(ls[-1], ['total', '2', '30', '30', '30'])

    def test_no_fault_before_the_file_is_there(self):
        # Base: no faults armed (ABORT and REFUSE 0); the counter does
        # not move without the file either.
        self.put(SEG, b'a')
        self.assertEqual(self.proxy.armed_segs, 0)


class TestAbort(Base):
    ABORT = 2

    def test_the_nth_segment_put_after_arming_is_aborted_at_half(self):
        self.assertEqual(self.put(SEG + 'a', b'p' * 1000)[0], 200)       # before arming: not counted
        open(self.arm, 'w').close()
        self.assertEqual(self.put(SEG + 'b', b'p' * 1000)[0], 200)       # 1st after arming
        self.assertEqual(self.put('skynbd/v1/vol/node/x', b'n' * 10)[0], 200)   # not a segment
        st, _, _ = self.put(SEG + 'c', b'p' * 1000)                       # 2nd: aborted
        self.assertIsNone(st)
        self.assertEqual(self.put(SEG + 'c', b'p' * 1000)[0], 200)       # the retry goes through
        ls = [self.col(x) for x in self.lines(5)]
        ab = [x for x in ls if x['outcome'] == 'aborted']
        self.assertEqual(len(ab), 1)
        self.assertEqual((ab[0]['key'], ab[0]['offered'], ab[0]['received'], ab[0]['status']),
                         (SEG + 'c', '1000', '500', '-'))
        up = [r for r in self.up.requests if r['key'] == SEG + 'c']
        self.assertEqual([r['complete'] for r in up], [False, True])
        self.assertEqual(len(up[0]['body']), 500)


class TestAbortAws(Base):
    ABORT = 1

    def test_an_aws_chunked_segment_is_aborted_at_half_its_object(self):
        open(self.arm, 'w').close()
        data = b'k' * 10000
        framed = aws_frame(data, [4096, 4096, 1808])
        extra = b'Content-Encoding: aws-chunked\r\nx-amz-decoded-content-length: 10000\r\n'
        self.assertIsNone(self.put(SEG, framed, extra)[0])
        r = self.col(self.lines(1)[0])
        self.assertEqual((r['offered'], r['received'], r['outcome']), ('10000', '5000', 'aborted'))


class TestRefuse(Base):
    REFUSE = 1

    def test_the_mth_segment_put_is_read_and_answered_503_unforwarded(self):
        open(self.arm, 'w').close()
        c = self.connect()
        st, h, body = self.put(SEG, b'm' * 777, c=c)
        self.assertEqual(st, 503)
        self.assertIn(b'SlowDown', body)
        self.assertEqual(self.put(SEG, b'm' * 777, c=c)[0], 200)        # the retry, on the same connection
        c[0].close()
        ls = [self.col(x) for x in self.lines(2)]
        self.assertEqual((ls[0]['offered'], ls[0]['received'], ls[0]['status'], ls[0]['outcome']),
                         ('777', '777', '503', 'refused'))
        self.assertEqual(ls[1]['outcome'], 'ok')
        self.assertEqual(len(self.up.requests), 1)                         # the refused one never left

    def test_a_refused_put_with_expect_gets_its_100_from_the_proxy(self):
        open(self.arm, 'w').close()
        c, f = self.connect()
        c.sendall(b'PUT /bkt/' + SEG.encode() + b' HTTP/1.1\r\nHost: h\r\nExpect: 100-continue\r\n'
                  b'Content-Length: 4\r\n\r\n')
        self.assertEqual(answer(f)[0], 100)
        c.sendall(b'abcd')
        self.assertEqual(answer(f)[0], 503)
        c.close()
        self.assertEqual(self.up.requests, [])


class TestMain(unittest.TestCase):
    def test_usage_errors_end_with_2(self):
        self.assertEqual(put_count.main(['--listen', 'x']), 2)
        base = ['--listen', '127.0.0.1:0', '--upstream', '127.0.0.1:1', '--bucket', 'b', '--refs-key', 'k',
                '--out', tempfile.mkdtemp()]
        self.assertEqual(put_count.main(base + ['--abort-put', '1']), 2)          # no --arm
        self.assertEqual(put_count.main(base + ['--arm', 'a', '--abort-put', '1', '--refuse-put', '1']), 2)


if __name__ == '__main__':
    unittest.main()
