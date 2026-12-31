"""A tiny MCP server for Graphelier's tests (stdio): `pid` says which process answers, so a test can stop it."""

import os

from mcp.server.fastmcp import FastMCP

server = FastMCP("pid")


@server.tool()
def pid() -> str:
    """The process id of this server."""
    return str(os.getpid())


if __name__ == "__main__":
    server.run()
