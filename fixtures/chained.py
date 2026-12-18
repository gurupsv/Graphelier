from typing import TypedDict
from langgraph.graph import StateGraph, END


class S(TypedDict):
    text: str
    summary: str


def load(state: S) -> dict:
    return {"text": "hello"}


def summarize(state: S) -> dict:
    return {"summary": state["text"][:10]}


def publish(state: S) -> dict:
    return {}


def cleanup(state: S) -> dict:
    return {}

workflow = StateGraph(S)
workflow.add_node("load", load)
workflow.add_node("summarize", summarize)
workflow.add_node("publish", publish)
workflow.add_node("cleanup", cleanup)
workflow.set_entry_point("load")
workflow.add_edge("load", "summarize")
workflow.add_edge("summarize", "publish")
workflow.add_edge("publish", "cleanup")
workflow.set_finish_point("cleanup")
app = workflow.compile()
