# inspect.py  — usage: python3 inspect.py may.js
import sys, re, json5  # pip install json5  (or: sudo pacman -S python-json5)

s = open(sys.argv[1]).read()
s = s[s.index("(") + 1 : s.rindex(")")]  # strip CanvasCycle.initScene( ... );
data = json5.loads(s)  # parses data only, runs no code


def show(v, name="root", depth=0):
    pad = "  " * depth
    if isinstance(v, dict):
        print(f"{pad}{name}: dict, {len(v)} keys")
        for i, (k, x) in enumerate(v.items()):
            if i >= 12 and len(v) > 16:
                print(f"{pad}  ... {len(v) - 12} more keys, e.g. {list(v)[12:16]}")
                break
            show(x, k, depth + 1)
    elif isinstance(v, list):
        kind = type(v[0]).__name__ if v else "empty"
        print(f"{pad}{name}: list[{len(v)}] of {kind}")
        if v and isinstance(v[0], dict):
            show(v[0], "[0]", depth + 1)
    elif isinstance(v, str):
        print(f"{pad}{name}: str {v[:40]!r}")
    else:
        print(f"{pad}{name}: {type(v).__name__} = {v}")


show(data)
