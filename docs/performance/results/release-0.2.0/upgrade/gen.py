import sys, os, subprocess
src = open("/Users/liammorales/Projects/barnhouse/scripts/scale-benchmark.py").read()
src = src.rsplit("\nmain()", 1)[0]
ns = {"__name__": "scalebench", "__file__": "/Users/liammorales/Projects/barnhouse/scripts/scale-benchmark.py"}
exec(compile(src, "scale-benchmark.py", "exec"), ns)
repo, size = sys.argv[1], int(sys.argv[2])
ns["synthetic_repo"](size)(repo)
