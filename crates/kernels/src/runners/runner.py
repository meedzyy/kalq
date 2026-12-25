# kalq Python kernel runner. Protocol: u32 big-endian length + JSON frames on a private copy of the
# original stdin/stdout; fd 0/1 are re-pointed so user prints/reads cannot corrupt the framing.
import ast, io, json, os, struct, sys, traceback

_in = os.fdopen(os.dup(0), "rb")
_out = os.fdopen(os.dup(1), "wb")
os.dup2(2, 1)
_devnull = os.open(os.devnull, os.O_RDONLY)
os.dup2(_devnull, 0)


def _send(obj):
    data = json.dumps(obj).encode()
    _out.write(struct.pack(">I", len(data)) + data)
    _out.flush()


def _recv():
    head = _in.read(4)
    if len(head) < 4:
        return None
    (n,) = struct.unpack(">I", head)
    body = _in.read(n)
    return json.loads(body)


try:
    import pyarrow as pa
    import pyarrow.ipc  # noqa: F401
except ImportError:
    _send({"op": "ready", "error": "pyarrow is required for the kalq Python kernel; install it with: pip install pyarrow pandas"})
    sys.exit(1)
try:
    import pandas as pd
except ImportError:
    pd = None


def _to_table(obj):
    if isinstance(obj, pa.Table):
        return obj
    if isinstance(obj, pa.RecordBatch):
        return pa.Table.from_batches([obj])
    if pd is not None and isinstance(obj, pd.DataFrame):
        return pa.Table.from_pandas(obj, preserve_index=False)
    if pd is not None and isinstance(obj, pd.Series):
        return pa.Table.from_pandas(obj.to_frame(), preserve_index=False)
    if isinstance(obj, dict):
        return pa.table(obj)
    if isinstance(obj, (list, tuple)):
        return pa.Table.from_pylist(list(obj))
    raise TypeError("kalq.output expects a pandas DataFrame, pyarrow Table, dict of columns or list of row dicts, got " + type(obj).__name__)


class KALQ:
    def __init__(self):
        self.tables = {}
        self.arrow = {}
        self._outputs = {}
        self._result = None
        self._has_result = False

    def output(self, name, obj):
        self._outputs[str(name)] = _to_table(obj)

    def result(self, value):
        self._result = value
        self._has_result = True

    def chart(self, option_or_spec, data=None):
        """Return a chart the notebook renders inline.

        `option_or_spec` is an ECharts option dict, or a chart spec dict ({"mark": ..., "encodings":
        ..., "source": {"table": "T"} or {"sql": "..."}}). With `data` (a DataFrame, Arrow table, dict of
        columns or list of row dicts) an option gets `dataset.source` filled in, header row first."""
        if not isinstance(option_or_spec, dict):
            raise TypeError("kalq.chart expects an ECharts option or chart spec dict, got " + type(option_or_spec).__name__)
        payload = dict(option_or_spec)
        if data is not None:
            t = _to_table(data)
            payload["dataset"] = {"source": [list(t.column_names)] + [list(r.values()) for r in t.to_pylist()]}
        safe = _json_safe(payload)
        if safe is None:
            raise TypeError("kalq.chart payload is not JSON serialisable")
        value = {"__kalq_chart__": safe}
        self.result(value)
        return value

    def _reset(self):
        self.tables, self.arrow, self._outputs = {}, {}, {}
        self._result, self._has_result = None, False


def _default(o):
    if hasattr(o, "tolist"):
        return o.tolist()
    if hasattr(o, "item"):
        return o.item()
    if hasattr(o, "isoformat"):
        return o.isoformat()
    raise TypeError(type(o).__name__)


def _json_safe(v):
    if v is None:
        return None
    try:
        return json.loads(json.dumps(v, default=_default, allow_nan=False))
    except Exception:
        return None


kalq = KALQ()
G = {"__name__": "__kalq_kernel__", "kalq": kalq}

try:
    _ver = sys.version.split()[0]
except Exception:
    _ver = ""
_send({"op": "ready", "version": "Python " + _ver, "pandas": pd is not None, "pyarrow": pa.__version__})


def _run(req):
    kalq._reset()
    for t in req.get("inputs", []):
        tbl = pa.ipc.open_file(pa.memory_map(t["path"], "r")).read_all()
        kalq.arrow[t["name"]] = tbl
        kalq.tables[t["name"]] = tbl.to_pandas() if pd is not None else tbl
    saved = sys.stdout
    buf = io.StringIO()
    sys.stdout = buf
    value = None
    try:
        tree = ast.parse(req["code"], "<cell>", "exec")
        last = None
        if tree.body and isinstance(tree.body[-1], ast.Expr):
            last = ast.Expression(tree.body.pop().value)
        exec(compile(tree, "<cell>", "exec"), G)
        if last is not None:
            value = eval(compile(last, "<cell>", "eval"), G)
    except BaseException as e:  # noqa: BLE001 - user code
        sys.stdout = saved
        tb = traceback.format_exc()
        return {"ok": False, "error": "%s: %s" % (type(e).__name__, e), "traceback": tb, "stdout": buf.getvalue()}
    finally:
        sys.stdout = saved
    if kalq._has_result:
        value = kalq._result
    outputs = []
    for i, (name, tbl) in enumerate(kalq._outputs.items()):
        path = os.path.join(req["outdir"], "out_%d.arrow" % i)
        with pa.OSFile(path, "wb") as sink:
            with pa.ipc.new_file(sink, tbl.schema) as w:
                w.write_table(tbl)
        outputs.append({"name": name, "path": path, "format": "ipc"})
    kalq.tables, kalq.arrow = {}, {}
    return {"ok": True, "stdout": buf.getvalue(), "value": _json_safe(value), "outputs": outputs}


while True:
    req = _recv()
    if req is None or req.get("op") == "shutdown":
        break
    if req.get("op") == "ping":
        _send({"id": req.get("id"), "ok": True})
        continue
    try:
        resp = _run(req)
    except BaseException as e:  # noqa: BLE001
        resp = {"ok": False, "error": "%s: %s" % (type(e).__name__, e), "traceback": traceback.format_exc()}
    resp["id"] = req.get("id")
    _send(resp)
