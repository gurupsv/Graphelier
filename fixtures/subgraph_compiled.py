"""A graph that runs another compiled graph as one of its nodes (LangGraph subgraph, shared state keys)."""

from typing import TypedDict

from langgraph.graph import END, START, StateGraph


class State(TypedDict, total=False):
    topic: str
    notes: str
    report: str


def research(state: State) -> dict:
    return {"notes": f"notes on {state['topic']}"}


research_builder = StateGraph(State)
research_builder.add_node("research", research)
research_builder.add_edge(START, "research")
research_builder.add_edge("research", END)
research_graph = research_builder.compile()


def write_report(state: State) -> dict:
    return {"report": state["notes"].upper()}


builder = StateGraph(State)
builder.add_node("research_team", research_graph)
builder.add_node("summarise", research_builder.compile())
builder.add_node("write_report", write_report)
builder.add_edge(START, "research_team")
builder.add_edge("research_team", "summarise")
builder.add_edge("summarise", "write_report")
builder.add_edge("write_report", END)
app = builder.compile()
