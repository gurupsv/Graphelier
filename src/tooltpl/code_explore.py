def run():
    return cli("explore", "-p", root, "--max-files", str(env_limit("GRAPHLR_CODEGRAPH_MAX_FILES", 5)), "--", *one_line(query, "query").split(), cap=18000)
