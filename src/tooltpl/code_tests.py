def run():
    if not paths:
        raise ValueError("`paths` is empty: pass the project-relative source files you changed")
    return cli("affected", "-p", root, "-q", "--", *[relative(resolve(p)) for p in paths[:40]])
