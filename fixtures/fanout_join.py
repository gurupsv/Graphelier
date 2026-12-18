from typing import TypedDict
from langgraph.graph import StateGraph, START, END


class State(TypedDict):
    q: str


def split(state: State) -> dict:
    return {}


def search_web(state: State) -> dict:
    return {}


def search_docs(state: State) -> dict:
    return {}


def combine(state: State) -> dict:
    return {}


b = StateGraph(State)
b.add_node("split", split)
b.add_node("search_web", search_web)
b.add_node("search_docs", search_docs)
b.add_node(
    "combine",
    combine,
)
b.add_edge(START, "split")
b.add_edge("split", "search_web")
b.add_edge("split", "search_docs")
b.add_edge(["search_web", "search_docs"], "combine")
b.add_edge("combine", END)
app = b.compile()
