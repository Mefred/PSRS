import csv
import subprocess
import tempfile
from pathlib import Path
import sys

rows = list(csv.DictReader(sys.stdin))
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    source = root / "targets.c"
    source.write_text("#include <stdint.h>\n" + "\n".join(
        f"uint32_t f{r['id']}(uint32_t x) {{ return x * UINT32_C({r['a']}) + UINT32_C({r['b']}); }}"
        for r in rows))
    for compiler in ("gcc", "clang"):
        print(subprocess.check_output([compiler, "--version"], text=True).splitlines()[0], file=sys.stderr)
        for opt in ("-Os", "-Oz"):
            obj = root / "targets.o"
            subprocess.run([compiler, opt, "-fno-stack-protector", "-fno-asynchronous-unwind-tables",
                            "-fcf-protection=none", "-c", str(source), "-o", str(obj)], check=True)
            sizes = {}
            for line in subprocess.check_output(["nm", "-S", "--defined-only", str(obj)], text=True).splitlines():
                parts = line.split()
                if len(parts) == 4 and parts[3].startswith("f"):
                    sizes[parts[3][1:]] = int(parts[1], 16)
            for r in rows:
                r[compiler + opt] = sizes[r["id"]]
writer = csv.DictWriter(sys.stdout, fieldnames=list(rows[0]))
writer.writeheader()
writer.writerows(rows)
