"""Count instructions, branches and calls in the per-frame update functions of
the two DirectX 12 builds. Usage: python -I asm_compare.py <cpp.s> <rust.s>"""
import collections, re, sys


def functions(path):
    out, name, body = {}, None, []
    for line in open(path, encoding="utf-8", errors="replace"):
        m = re.match(r'^"?([^\s:"#][^\s"]*)"?:', line)
        if m and not m.group(1).startswith((".L", "$", "Ltmp", ".")):
            # Leaf functions have no .seh_endproc, so a new symbol also ends one.
            if name is not None:
                out[name] = body
            name, body = m.group(1), []
            continue
        if name is None:
            continue
        if ".seh_endproc" in line:
            out[name] = body
            name = None
            continue
        s = line.split("#")[0].strip()
        if s and not s.startswith(".") and not s.endswith(":"):
            body.append(s)
    if name is not None:
        out[name] = body
    return out


for label, path in (("C++", sys.argv[1]), ("Rust", sys.argv[2])):
    found = functions(path)
    for kind in ("Classic", "Cluster"):
        names = [n for n in found if kind in n and "build" in n and "inputs" not in n]
        for n in names:
            ins = [i.split()[0] for i in found[n]]
            calls = collections.Counter(i[len("call"):].strip() for i in found[n] if i.startswith("call"))
            panics = sum(v for k, v in calls.items() if "panic" in k or "index" in k or "fail" in k)
            print(f"{label:4} {kind}::build instructions={len(ins)} cond_branches={sum(i.startswith('j') and i != 'jmp' for i in ins)} "
                  f"calls={sum(calls.values())} panic_calls={panics}")
            for k, v in calls.items():
                print(f"       {v} x {k[:110]}")
