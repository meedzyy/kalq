#!/usr/bin/env python3
"""Track F: measure Arrow IPC transfer overhead for out-of-process kernels.

Run:  uv run --with pyarrow python bench/f_arrow_ipc.py [rows]
Scenarios (table = rows x [int64, float64, float64, utf8 short string]):
  1. in-process IPC stream serialise + deserialise to memory (pure codec cost)
  2. parent -> child over an OS pipe (stdin), child reads all batches, replies row count
  3. round trip: parent -> child -> parent over pipes (kernel echoes the table back)
  4. IPC file written to disk, child memory-maps it (zero-copy read), returns sum
  5. bare subprocess spawn of a Python kernel (startup latency floor)
Reports wall time and effective GB/s (IPC payload bytes / time).
"""
import os, subprocess, sys, time, tempfile
import pyarrow as pa, pyarrow.compute as pc

ROWS = int(sys.argv[1]) if len(sys.argv) > 1 else 10_000_000
BATCH = 1 << 16  # 65,536 rows/batch

CHILD_READ = r'''
import sys, pyarrow as pa
r = pa.ipc.open_stream(sys.stdin.buffer)
n = 0
for b in r: n += b.num_rows
sys.stdout.write(str(n)); sys.stdout.flush()
'''
CHILD_ECHO = r'''
import sys, pyarrow as pa
r = pa.ipc.open_stream(sys.stdin.buffer)
w = pa.ipc.new_stream(sys.stdout.buffer, r.schema)
for b in r: w.write_batch(b)
w.close(); sys.stdout.flush()
'''
CHILD_PERSIST = r'''
# persistent kernel: frames = 8-byte little-endian length + one Arrow IPC stream
import sys, struct, pyarrow as pa
inp, out = sys.stdin.buffer, sys.stdout.buffer
def readn(n):
    chunks = []
    while n:
        c = inp.read(n)
        if not c: return None
        chunks.append(c); n -= len(c)
    return b"".join(chunks)
while True:
    h = readn(8)
    if h is None: break
    data = readn(struct.unpack("<Q", h)[0])
    t = pa.ipc.open_stream(pa.py_buffer(data)).read_all()   # zero-copy view
    s = pa.BufferOutputStream()
    with pa.ipc.new_stream(s, t.schema) as w: w.write_table(t)
    b = s.getvalue()
    out.write(struct.pack("<Q", b.size)); out.write(b); out.flush()
'''
CHILD_MMAP = r'''
import sys, pyarrow as pa, pyarrow.compute as pc
with pa.memory_map(sys.argv[1]) as src:
    t = pa.ipc.open_file(src).read_all()
    sys.stdout.write(str(pc.sum(t.column("f1")).as_py()))
'''

def make_table(n):
    import numpy as np
    rng = np.random.default_rng(42)
    return pa.table({
        "i": pa.array(np.arange(n, dtype="int64")),
        "f1": pa.array(rng.random(n)),
        "f2": pa.array(rng.standard_normal(n)),
        "s": pa.array(np.array(["cat_a", "cat_b", "cat_c", "cat_d"])[rng.integers(0, 4, n)]),
    })

def best(fn, reps=3):
    ts = []
    for _ in range(reps):
        t0 = time.perf_counter(); fn(); ts.append(time.perf_counter() - t0)
    return min(ts)

def main():
    t = make_table(ROWS)
    batches = t.to_batches(max_chunksize=BATCH)
    sink = pa.BufferOutputStream()
    with pa.ipc.new_stream(sink, t.schema) as w:
        for b in batches: w.write_batch(b)
    buf = sink.getvalue(); nbytes = buf.size
    print(f"rows={ROWS:,} ipc_bytes={nbytes/1e6:.1f} MB batch_rows={BATCH}")

    prealloc = pa.allocate_buffer(nbytes + (1 << 20))
    def encode():
        s = pa.FixedSizeBufferWriter(prealloc)
        with pa.ipc.new_stream(s, t.schema) as w:
            for b in batches: w.write_batch(b)
    def decode():
        pa.ipc.open_stream(buf).read_all()
    def encode_growable():
        s = pa.BufferOutputStream()
        with pa.ipc.new_stream(s, t.schema) as w:
            for b in batches: w.write_batch(b)
    def pipe_one_way():
        p = subprocess.Popen([sys.executable, "-c", CHILD_READ], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        with pa.ipc.new_stream(p.stdin, t.schema) as w:
            for b in batches: w.write_batch(b)
        p.stdin.close(); out = p.stdout.read(); p.wait(); assert int(out) == ROWS
    def pipe_round_trip():
        import threading
        p = subprocess.Popen([sys.executable, "-c", CHILD_ECHO], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        def feed():
            with pa.ipc.new_stream(p.stdin, t.schema) as w:
                for b in batches: w.write_batch(b)
            p.stdin.close()
        th = threading.Thread(target=feed); th.start()
        back = pa.ipc.open_stream(p.stdout).read_all(); th.join(); p.wait()
        assert back.num_rows == ROWS
    tmp = os.path.join(tempfile.mkdtemp(), "t.arrow")
    def file_write():
        with pa.OSFile(tmp, "wb") as f, pa.ipc.new_file(f, t.schema) as w:
            for b in batches: w.write_batch(b)
    def file_mmap():
        out = subprocess.run([sys.executable, "-c", CHILD_MMAP, tmp], capture_output=True, check=True).stdout
        float(out)
    def spawn():
        subprocess.run([sys.executable, "-c", "import pyarrow"], check=True)

    import threading
    import struct
    kp = subprocess.Popen([sys.executable, "-c", CHILD_PERSIST], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    def rd(n):
        chunks = []
        while n:
            c = kp.stdout.read(n); chunks.append(c); n -= len(c)
        return b"".join(chunks)
    def persistent_rt(tbl=t, bl=batches):
        s = pa.BufferOutputStream()
        with pa.ipc.new_stream(s, tbl.schema) as w:
            for b in bl: w.write_batch(b)
        payload = s.getvalue()
        def feed():
            kp.stdin.write(struct.pack("<Q", payload.size)); kp.stdin.write(payload); kp.stdin.flush()
        th = threading.Thread(target=feed); th.start()
        n = struct.unpack("<Q", rd(8))[0]
        back = pa.ipc.open_stream(pa.py_buffer(rd(n))).read_all(); th.join()
        assert back.num_rows == tbl.num_rows
    small = t.slice(0, 1000); small_b = small.to_batches()
    persistent_rt(small, small_b)  # warm
    small_lat = best(lambda: persistent_rt(small, small_b), 20)
    sp = best(spawn, 5)
    file_write()
    rows = [("in-process IPC encode into preallocated buffer", best(encode)),
            ("in-process IPC decode from buffer (zero-copy)", best(decode)),
            ("in-process IPC encode into growable buffer", best(encode_growable)),
            ("IPC file write to local SSD", best(file_write)),
            ("pipe parent->kernel (incl. spawn)", best(pipe_one_way)),
            ("pipe round trip parent->kernel->parent (incl. spawn)", best(pipe_round_trip)),
            ("kernel mmap read of IPC file + sum column (incl. spawn)", best(file_mmap)),
            ("persistent kernel round trip, full table (warm, no spawn)", best(persistent_rt)),
            ("persistent kernel round trip, 1k rows (latency floor)", small_lat),
            ("python kernel spawn + import pyarrow (floor)", sp)]
    print(f"{'scenario':55s} {'ms':>9s} {'GB/s':>7s} {'GB/s ex-spawn':>13s}")
    for name, s in rows:
        ex = s - sp if "incl. spawn" in name else s
        if "floor" in name:
            print(f"{name:55s} {s*1e3:9.3f} {'-':>7s} {'-':>13s}"); continue
        gbs = nbytes / s / 1e9
        gbx = nbytes / ex / 1e9 if ex > 0 else float("nan")
        print(f"{name:55s} {s*1e3:9.1f} {gbs:7.2f} {gbx:13.2f}")

if __name__ == "__main__":
    main()
