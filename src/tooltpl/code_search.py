def run():
    args = ["query", "-p", root, "-l", str(max(1, min(limit, 30)))]
    if kind.strip():
        args += ["-k", one_line(kind, "kind")]
    return cli(*args, "--", one_line(query, "query"))
