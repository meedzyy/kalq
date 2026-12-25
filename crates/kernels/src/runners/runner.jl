# kalq Julia kernel runner (needs packages: Arrow, JSON3). Same framing as the Python runner.
const proto_in = stdin
const proto_out = stdout   # keep the original stream; user prints go to a redirected one
try
    @eval using Arrow, JSON3
catch e
    msg = Vector{UInt8}("{\"op\":\"ready\",\"error\":\"Julia packages Arrow and JSON3 are required: using Pkg; Pkg.add([\\\"Arrow\\\",\\\"JSON3\\\"])\"}")
    write(proto_out, hton(UInt32(length(msg))), msg); flush(proto_out)
    exit(1)
end

send(obj) = (msg = Vector{UInt8}(JSON3.write(obj)); write(proto_out, hton(UInt32(length(msg))), msg); flush(proto_out))
function recv()
    h = read(proto_in, 4)
    length(h) < 4 && return nothing
    n = ntoh(reinterpret(UInt32, h)[1])
    JSON3.read(String(read(proto_in, n)))
end

module KALQ
    tables = Dict{String,Any}()
    outputs = Dict{String,Any}()
    result = nothing
    has_result = false
    output(name, tbl) = (outputs[string(name)] = tbl)
    set_result(v) = (global result = v; global has_result = true)
end
kalq = KALQ
send(Dict("op" => "ready", "version" => "Julia " * string(VERSION)))

function run(req)
    empty!(KALQ.tables); empty!(KALQ.outputs); KALQ.result = nothing; KALQ.has_result = false
    for t in get(req, :inputs, [])
        KALQ.tables[String(t.name)] = Arrow.Table(String(t.path))
    end
    tmp = tempname()
    value = nothing
    err = nothing
    open(tmp, "w") do io
        redirect_stdout(io) do
            try
                ex = Meta.parseall(String(req.code))
                for e in ex.args
                    e isa LineNumberNode && continue
                    value = Core.eval(Main, e)
                end
            catch e
                err = (sprint(showerror, e), sprint(Base.show_backtrace, catch_backtrace()))
            end
            flush(stdout)
        end
    end
    out = read(tmp, String); rm(tmp; force = true)
    err !== nothing && return Dict("ok" => false, "error" => err[1], "traceback" => err[2], "stdout" => out)
    KALQ.has_result && (value = KALQ.result)
    outputs = []
    for (i, (name, tbl)) in enumerate(KALQ.outputs)
        p = joinpath(String(req.outdir), "out_$(i - 1).arrow")
        Arrow.write(p, tbl)
        push!(outputs, Dict("name" => name, "path" => p, "format" => "ipc"))
    end
    v = try JSON3.read(JSON3.write(value)) catch; nothing end
    Dict("ok" => true, "stdout" => out, "value" => v, "outputs" => outputs)
end

while true
    req = recv()
    (req === nothing || get(req, :op, "") == "shutdown") && break
    if get(req, :op, "") == "ping"
        send(Dict("id" => req.id, "ok" => true)); continue
    end
    resp = try run(req) catch e Dict("ok" => false, "error" => sprint(showerror, e), "traceback" => "") end
    resp["id"] = req.id
    send(resp)
end
