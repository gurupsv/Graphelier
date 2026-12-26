"""A supervisor that hands work to four agents, each of which reports back to it. Used by the line routing tests."""
from typing import TypedDict

from langgraph.graph import END, START, StateGraph


class State(TypedDict):
    next: str


def supervisor(s: State) -> dict:
    return {}


def researcher(s: State) -> dict:
    return {}


def coder(s: State) -> dict:
    return {}


def writer(s: State) -> dict:
    return {}


def reviewer(s: State) -> dict:
    return {}


def pick(s: State) -> str:
    return s["next"]


g = StateGraph(State)
g.add_node("supervisor", supervisor)
g.add_node("researcher", researcher)
g.add_node("coder", coder)
g.add_node("writer", writer)
g.add_node("reviewer", reviewer)
g.add_edge(START, "supervisor")
g.add_conditional_edges("supervisor", pick, {"research": "researcher", "code": "coder", "write": "writer", "review": "reviewer", "done": END})
g.add_edge("researcher", "supervisor")
g.add_edge("coder", "supervisor")
g.add_edge("writer", "supervisor")
g.add_edge("reviewer", "supervisor")
app = g.compile()
