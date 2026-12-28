"""Several functions share a name: each node runs the one Python finds from the line that adds it."""
from typing import Literal, TypedDict

from langgraph.graph import END, START, StateGraph
from langgraph.types import Command


class State(TypedDict, total=False):
    topic: str
    text: str
    score: int


class Planner:
    """Not used by the graph, but it has methods named like two nodes and the router."""

    def plan(self, llm, topic: str):
        return llm.invoke(f"Plan {topic}")

    def write(self, state: State) -> Command[Literal["publish"]]:
        return Command(goto="publish")

    def route(self, state: State) -> str:
        return "write"


def limit(value: int) -> int:
    def check(state: State) -> int:
        return min(value, state["score"])

    return check({"score": value})


def plan(state: State) -> dict:
    """The function of the plan node."""
    return {"text": state["topic"]}


def write(state: State) -> dict:
    """The function of the write node."""
    return {"text": state["text"] + "."}


def check(state: State) -> dict:
    """The function of the check node."""
    return {"score": limit(3)}


def route(state: State) -> str:
    if state["score"] >= 3:
        return "publish"
    return "write"


class Outbox:
    def publish(self, state: State) -> dict:
        """The method of the publish node."""
        return {"text": state["text"].strip()}


class Archive:
    def publish(self, llm, state: State) -> dict:
        return llm.invoke(state["text"])


outbox = Outbox()

builder = StateGraph(State)
builder.add_node("plan", plan)
builder.add_node("write", write)
builder.add_node("check", check)
builder.add_node("publish", outbox.publish)
builder.add_edge(START, "plan")
builder.add_edge("plan", "write")
builder.add_edge("write", "check")
builder.add_conditional_edges("check", route, {"publish": "publish", "write": "write"})
builder.add_edge("publish", END)
graph = builder.compile()
