def run():
    args = ["explore", "-p", root]
    if max_files > 0:
        args += ["--max-files", str(min(max_files, 20))]
    return cli(*args, "--", one_line(query, "query"), cap=20000, timeout=120)
