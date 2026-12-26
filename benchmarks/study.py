"""Linux x86-64. Run from the repo root after cargo build --release --example study."""
import argparse
import csv
from collections import defaultdict
from pathlib import Path
import os
import subprocess as sp
import tempfile
import time

parser = argparse.ArgumentParser()
parser.add_argument("--out", type=Path, required=True)
parser.add_argument("--seed", default="818316957", type=int)
parser.add_argument("--cranelift", action="store_true")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
driver = Path("target/release/examples/study").resolve()
reps = 5


def run(command, **kw):
    return sp.check_output(command, text=True, **kw)


def measure(command, stream=None):
    start = time.perf_counter_ns()
    proc = sp.Popen(command, stdout=stream)
    _, status, usage = os.wait4(proc.pid, 0)
    elapsed = time.perf_counter_ns() - start
    proc.returncode = os.waitstatus_to_exitcode(status)
    if proc.returncode:
        raise sp.CalledProcessError(proc.returncode, command)
    return elapsed, usage.ru_maxrss


def sources(row):
    """Independent translations of the frozen input. All arithmetic wraps."""
    name, ir = row["family"], row["listing"]
    if name == "sum":
        return ("for (U i=0;i<y;i++) z+=((const U*)x)[i];return z;",
                "for i in 0..y {z+=*((x as *const u64).add(i as usize));}z")
    if name == "dot":
        return ("U r=0;for(U i=0;i<y;i++) r+=((const U*)x)[i]*((const U*)z)[i];return r;",
                "let mut r=0u64;for i in 0..y {r+=*((x as *const u64).add(i as usize))* *((z as *const u64).add(i as usize));}r")
    if name == "wcslen":
        return ("U n=0;while(((const uint32_t*)x)[n]) n++;return n;",
                "let mut i=0;while *((x as *const u32).add(i))!=0{i+=1;}i as u64")
    if name == "distance":
        return ("return x<y?y-x:x-y;", "if x<y{y-x}else{x-y}")
    c, rust = [], []
    for i, token in enumerate(ir.rstrip(";").split(";")):
        if token[0] == "a":
            expr = "xyz"[int(token[1:])]
        elif token[0] == "c":
            expr = token[1:]
        else:
            a, b = token[1:].split(":")
            expr = f"v{a}{token[0]}v{b}"
        c.append(f"U v{i}={expr}{'ULL' if token[0]=='c' else ''};")
        if token[0] in "+-*":
            method = {"+":"add", "-":"sub", "*":"mul"}[token[0]]
            expr = f"v{a}.wrapping_{method}(v{b})"
        rust.append(f"let v{i}:u64={expr};")
    return "".join(c) + f"return v{i};", "".join(rust) + f"v{i}"


def runner(inputs):
    # Identical C driver, independent translation units, no cross-TU inlining.
    head = """#include <stdint.h>
#include <stdio.h>
#include <time.h>
typedef uint64_t U;
static U a[64],b[64];
static uint32_t chars[65];
static U ns(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);
return t.tv_sec*1000000000ULL+t.tv_nsec;}
"""
    calls = ["int main(void){for(U i=0;i<64;i++) {a[i]=i*0xcafef00dd15ea5e5ULL;b[i]=~a[i];chars[i]=1+i;}"]
    for row in inputs:
        i = row["id"]
        head += f"extern U f{i}(U,U,U);\n"
        x = "(U)a" if row["family"] == "sum" else "(j*0x9e3779b97f4a7c15ULL)"
        y = "j%65" if row["family"] == "sum" else "(j*0x94d049bb133111ebULL)"
        z = "~j"
        if row["family"] == "dot":
            x, y, z = "(U)a", "j%65", "(U)b"
        elif row["family"] == "wcslen":
            x = "(U)(chars+j%65)"
        calls.append(f"""{{U h=0,t=ns();for(U j=0;j<32768;j++)
h=h*31+f{i}({x},{y},{z});
U d=ns()-t;printf("{i},%lu,%lu\\n",d,h);}}""")
    return head + "\n".join(calls) + "return 0;}"


def object_sizes(path):
    result = {}
    for line in run(["nm", "-S", "--defined-only", path]).splitlines():
        parts = line.split()
        if len(parts) == 4 and parts[3].startswith("f") and parts[3][1:].isdigit():
            result[parts[3][1:]] = int(parts[1], 16)
    return result


def write(filename, header, data):
    with (out / filename).open("w", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(header.split(","))
        w.writerows(data)


raw = run([driver, "rows", str(args.seed)])
(out / "stages.csv").write_text(raw)
rows = list(csv.DictReader(raw.splitlines()))
inputs = [r for r in rows if r["rep"] == "0" and r["stage"] == "Baseline"]
expected = {r["id"]: int(r["bytes"]) for r in rows if r["stage"] == "Global"}
tools = [["gcc", "--version"], ["clang", "--version"], ["rustc", "-V"], ["as", "--version"]]
if args.cranelift:
    tools.append(["rustc", "+nightly", "-V"])
(out / "versions.txt").write_text("\n".join(run(c).splitlines()[0] for c in tools)
    + f"\nseed {args.seed}\ndriver_bytes {driver.stat().st_size}\n"
    + next((line for line in Path("/proc/cpuinfo").read_text().splitlines()
            if line.startswith("model name")), "") + "\n")
cold, runtime, sizes, checks = [], [], {}, {}
root = Path.cwd()
with tempfile.TemporaryDirectory(dir=out) as folder:
    os.chdir(folder)
    c = ["#include <stdint.h>\ntypedef uint64_t U;"]
    rust = ["#![no_std]\n#![allow(unused)]"]
    for row in inputs:
        i = row["id"]
        c_body, rust_body = sources(row)
        c.append(f"U f{i}(U x,U y,U z){{{c_body}}}")
        rust.append(f'#[no_mangle] pub unsafe extern "C" fn f{i}(x:u64,y:u64,mut z:u64)->u64{{{rust_body}}}')
    Path("batch.c").write_text("\n".join(c))
    Path("batch.rs").write_text("\n".join(rust))
    Path("runner.c").write_text(runner(inputs))
    sp.run(["gcc", "-O2", "-c", "runner.c"], check=True)
    jobs = {"PSRS": ["gcc", "-c", "batch.s", "-o", "batch.o"]}
    for compiler in ("gcc", "clang"):
        for opt in ("-Os", "-Oz"):
            flags = ["-fno-ipa-icf"] if compiler == "gcc" else []
            jobs[compiler + opt] = [compiler, opt, *flags, "-fno-stack-protector",
                "-fno-asynchronous-unwind-tables", "-fcf-protection=none", "-c", "batch.c", "-o", "batch.o"]
    if args.cranelift:
        jobs["Cranelift"] = ["rustc", "+nightly", "-Zcodegen-backend=cranelift",
            "-Copt-level=s", "-Coverflow-checks=no", "-Cpanic=abort", "-Ccodegen-units=1",
            "--crate-type=lib", "--emit=obj", "batch.rs", "-o", "batch.o"]
    for rep in range(reps):
        names = list(jobs)
        for name in names[rep:] + names[:rep]:
            gen = rss = 0
            if name == "PSRS":
                with open("batch.s", "w") as stream:
                    gen, rss = measure([driver, "asm", str(args.seed)], stream)
            elapsed, peak = measure(jobs[name])
            sp.run(["gcc", "-no-pie", "-s", "runner.o", "batch.o", "-o", "runner"], check=True)
            cold.append([name, rep, gen, elapsed, gen+elapsed, max(peak,rss),
                         Path("batch.o").stat().st_size, Path("runner").stat().st_size])
            observed = object_sizes("batch.o")
            assert set(observed) == set(expected)
            if name == "PSRS":
                assert observed == expected
            assert sizes.setdefault(name, observed) == observed
            result = run(["./runner"]).splitlines()
            assert len(result) == len(inputs)
            for line in result:
                i, elapsed, checksum = line.split(",")
                if checks.setdefault(i, checksum) != checksum:
                    raise ValueError(f"runtime mismatch {i} {name} rep {rep}")
                runtime.append([name, i, rep, elapsed, checksum])

    # Handwritten references for two fixed functions only, matched ABI.
    fixed = [r for r in inputs if r["family"] in ("sum", "distance")]
    assembly = (root / "benchmarks/references.S").read_text()
    for row in fixed:
        assembly = assembly.replace("REF_" + row["family"], "f" + row["id"])
    Path("manual.s").write_text(assembly)
    Path("fixed.c").write_text(runner(fixed))
    sp.run(["gcc", "-c", "manual.s"], check=True)
    sp.run(["gcc", "-O2", "-no-pie", "fixed.c", "manual.o", "-o", "manual"], check=True)
    manual = object_sizes("manual.o")
    for line in run(["./manual"]).splitlines():
        i, _, h = line.split(",")
        assert checks[i] == h
    write("manual.csv", "id,family,psrs_bytes,hand_bytes",
          [[r["id"], r["family"], expected[r["id"]], manual[r["id"]]] for r in fixed])
    os.chdir(root)

write("cold.csv", "backend,rep,generate_asm_ns,compile_or_assemble_ns,total_ns,peak_kib,object_bytes,executable_bytes", cold)
write("runtime.csv", "backend,id,rep,ns_per_32768,checksum", runtime)
write("sizes.csv", "id,family," + ",".join(sizes),
      [[r["id"], r["family"], *(s[r["id"]] for s in sizes.values())] for r in inputs])
groups = defaultdict(list)
for r in inputs:
    groups[r["family"]].append(r["id"])
    groups["all"].append(r["id"])
summary = []
for family, ids in groups.items():
    for name, other in sizes.items():
        if name == "PSRS":
            continue
        pairs = [(expected[i], other[i]) for i in ids]
        summary.append([family,name,sum(a for a,b in pairs),sum(b for a,b in pairs),
                        sum(a<b for a,b in pairs),sum(a==b for a,b in pairs),sum(a>b for a,b in pairs)])
write("summary.csv", "family,backend,psrs_bytes,other_bytes,wins,ties,losses", summary)
