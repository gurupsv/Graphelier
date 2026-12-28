"""A tiny MCP server for Graphelier's tests (stdio): `shout` and `whisper`. Not a workflow."""

import os

from mcp.server.fastmcp import FastMCP

server = FastMCP("echo")


@server.tool()
def shout(text: str) -> str:
    """Upper-case a text (and say which RELAY_TEST_MCP value the server was given)."""
    return f"{text.upper()}! [{os.environ.get('RELAY_TEST_MCP', 'unset')}]"


@server.tool()
def whisper(text: str) -> str:
    """Lower-case a text."""
    return text.lower()


if __name__ == "__main__":
    server.run()
