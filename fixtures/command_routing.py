from typing import Literal, TypedDict
from langgraph.graph import StateGraph, START, END
from langgraph.types import Command


class State(TypedDict):
    n: int
    done: bool


def planner(state: State) -> Command[Literal["worker", "reviewer"]]:
    if state["n"] > 3:
        return Command(update={"done": True}, goto="reviewer")
    return Command(update={"n": state["n"] + 1}, goto="worker")


def worker(state: State) -> Command[Literal["planner"]]:
    return Command(goto="planner")


def reviewer(state: State) -> dict:
    return {"done": True}


builder = StateGraph(State)
builder.add_node("planner", planner)
builder.add_node("worker", worker)
builder.add_node("reviewer", reviewer)
builder.add_edge(START, "planner")
builder.add_edge("reviewer", END)
graph = builder.compile()
