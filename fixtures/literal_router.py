from typing import Literal, TypedDict
from langgraph.graph import StateGraph, START, END


class State(TypedDict):
    kind: str
    score: int


def classify(state: State) -> dict:
    return {}


def handle_a(state: State) -> dict:
    return {}


def handle_b(state: State) -> dict:
    return {}


def handle_other(state: State) -> dict:
    return {}


def pick(state: State) -> Literal["handle_a", "handle_b", "handle_other"]:
    if state["kind"] == "a":
        return "handle_a"
    elif state["score"] > 10:
        return "handle_b"
    return "handle_other"


g = StateGraph(State)
g.add_node("classify", classify)
g.add_node("handle_a", handle_a)
g.add_node("handle_b", handle_b)
g.add_node("handle_other", handle_other)
g.add_edge(START, "classify")
g.add_conditional_edges("classify", pick)
for n in ("handle_a", "handle_b", "handle_other"):
    g.add_edge(n, END)
app = g.compile()
