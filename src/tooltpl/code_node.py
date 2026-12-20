def run():
    if symbol.strip():
        args = ["node", "-p", root]
        if file.strip():
            args += ["-f", relative(resolve(file))]
        return cli(*args, "--", one_line(symbol, "symbol"))
    if not file.strip():
        raise ValueError("give `symbol` or `file`")
    return cli("node", "-p", root, "-f", relative(resolve(file)), "--symbols-only")
