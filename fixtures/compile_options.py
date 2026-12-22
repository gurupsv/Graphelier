"""Builder calls in loops over literal lists, and the arguments of compile()."""
from typing import TypedDict

from langgraph.checkpoint.memory import InMemorySaver
from langgraph.graph import END, START, StateGraph


class State(TypedDict):
    text: str


def clean(state: State):
    return {"text": state.get("text", "").strip()}


def shout(state: State):
    return {"text": state.get("text", "").upper()}


def sign(state: State):
    return {"text": state.get("text", "") + "!"}


STEPS = [("clean", clean), ("shout", shout), ("sign", sign)]

builder = StateGraph(State)
for name, step in STEPS:
    builder.add_node(name, step)
builder.add_edge(START, "clean")
builder.add_edge("clean", "shout")
builder.add_edge("shout", "sign")
for last in ["sign"]:
    builder.add_edge(last, END)

graph = builder.compile(checkpointer=InMemorySaver(), interrupt_before=["shout"], name="shouter")
