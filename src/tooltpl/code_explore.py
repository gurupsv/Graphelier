def run():
    return cli("explore", "-p", root, "--max-files", "5", "--", *one_line(query, "query").split(), cap=18000)
