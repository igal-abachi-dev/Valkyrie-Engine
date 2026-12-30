"""Emit IR and asm for both languages and summarise each kernel."""
import re, subprocess, sys, pathlib

here = pathlib.Path(__file__).resolve().parent
clang = sys.argv[1]
out = pathlib.Path(sys.argv[2]); out.mkdir(parents=True, exist_ok=True)
KERNELS = ["k_steer", "k_integrate", "k_separate", "k_burn", "k_hash"]

def run(*a):
    subprocess.run([str(x) for x in a], check=True)

for cpu in ["x86-64", "x86-64-v3"]:
    for kind, rs_emit, cpp_flag in [("s", "asm", "-S"), ("ll", "llvm-ir", "-S")]:
        rs = out / f"rust-{cpu}.{kind}"
        run("rustc", "--edition=2024", "--crate-type=lib", "-Copt-level=3", "-Ccodegen-units=1",
            f"-Ctarget-cpu={cpu}", "-Cllvm-args=-x86-asm-syntax=intel",
            f"--emit={rs_emit}={rs}", here / "kernels.rs")
        cpp = out / f"cpp-{cpu}.{kind}"
        extra = ["-emit-llvm"] if kind == "ll" else ["-masm=intel"]
        run(clang, "-std=c++23", "-O3", "-DNDEBUG", f"-march={cpu}", "-ffp-contract=off", cpp_flag, *extra,
            here / "kernels.cpp", "-o", cpp)

def body(text, name):
    m = re.search(rf"^{name}:.*?$(.*?)(?=^\s*\.seh_endproc|\Z)", text, re.M | re.S)
    return [l.strip() for l in m.group(1).splitlines()
            if l.startswith("\t") and not l.strip().startswith((".", "#"))] if m else []

print(f"{'kernel':12} {'cpu':10} {'lang':5} {'instr':>6} {'packed':>7} {'scalar':>7} {'calls':>6} {'panic':>6} {'cond-br':>8}")
for cpu in ["x86-64", "x86-64-v3"]:
    for k in KERNELS:
        for lang in ["rust", "cpp"]:
            ins = body((out / f"{lang}-{cpu}.s").read_text(errors="replace"), k)
            ops = [l.split()[0] for l in ins]
            packed = sum(bool(re.fullmatch(r"v?(add|sub|mul|div|sqrt|min|max|cmp\w*)ps", o)) for o in ops)
            scalar = sum(bool(re.fullmatch(r"v?(add|sub|mul|div|sqrt|min|max|cmp\w*)ss", o)) for o in ops)
            calls = sum(o == "call" for o in ops)
            panic = sum("panic" in l or "slice_index_fail" in l for l in ins)
            br = sum(o.startswith("j") and o != "jmp" for o in ops)
            print(f"{k:12} {cpu:10} {lang:5} {len(ins):6} {packed:7} {scalar:7} {calls:6} {panic:6} {br:8}")
