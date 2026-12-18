from typing import TypedDict
from langgraph.graph import StateGraph, START, END


class State(TypedDict):
    x: int


def a(state: State) -> dict:
    return {}


def b(state: State) -> dict:
    return {}


def c(state: State) -> dict:
    return {}


builder = StateGraph(State).add_sequence([a, b, c])
builder.add_edge(START, "a")
builder.add_edge("c", END)
graph = builder.compile()
