def run():
    way = (direction or "callers").strip().lower()
    if way not in ("callers", "callees", "impact", "implementations"):
        raise ValueError("direction must be one of callers, callees, impact, implementations")
    args = [way, "-p", root]
    if file.strip():
        args += ["-f", relative(resolve(file))]
    if way == "impact":
        args += ["-d", str(max(1, min(depth, 5)))]
    if way in ("callers", "callees"):
        args += ["-l", str(max(1, min(limit, 60)))]
    return cli(*args, "--", one_line(symbol, "symbol"))
