"""A router whose branch runs two nodes in parallel (Graphelier's export form of a branch with several destinations)."""
from typing import TypedDict

from langgraph.graph import END, START, StateGraph


class State(TypedDict, total=False):
    input: str
    left_done: bool
    right_done: bool
    solo_done: bool


def route(state: State) -> str:
    """Route"""
    if state["input"] == "both":
        return "branch_1"
    return "default"


def left(state: State) -> dict:
    return {"left_done": True}


def right(state: State) -> dict:
    return {"right_done": True}


def solo(state: State) -> dict:
    return {"solo_done": True}


graph = StateGraph(State)
graph.add_node("left", left)
graph.add_node("right", right)
graph.add_node("solo", solo)
graph.add_conditional_edges(START, lambda state: {"branch_1": ["branch_1:left", "branch_1:right"], "default": ["default"]}[route(state)], {"branch_1:left": "left", "branch_1:right": "right", "default": "solo"})
graph.add_edge("left", END)
graph.add_edge("right", END)
graph.add_edge("solo", END)
app = graph.compile()
