"""Triage workflow: the agents and how work flows between them.

A custom framework object instead of calling StateGraph directly.
"""
from typing import TypedDict

from framework import END, Agent, Workflow, route


class State(TypedDict, total=False):
    verdict: str
    tests_ok: bool


def after_preflight(state, ctx) -> str:
    if state.get("verdict") == "proceed":
        return "developer"
    return "finalize"


def after_developer(state, ctx) -> str:
    return "test_automator"


def after_tests(state, ctx) -> str:
    if state["tests_ok"]:
        return "code_reviewer"
    return "developer"


preflight = Agent(name="preflight", prompt="triage", light=True)

developer = Agent(
    name="developer", role="developer",
    trigger=lambda s: s.get("feedback_from", "initial"),   # a lambda inside the call
)

tester = Agent(name="test_automator", key="tests")

reviewer = Agent(name="code_reviewer", key="review")

finalizer = Agent(name="finalizer", node="finalize", key="final")

workflow = Workflow(
    agents=[preflight, developer, tester, reviewer, finalizer],
    state=State,
    start=lambda ctx: "preflight" if ctx.limits.get("use_preflight", 1) else "developer",
    routes={
        "preflight": route(after_preflight, "developer", "finalize"),
        "developer": route(after_developer, "test_automator", "finalize"),
        "test_automator": route(after_tests, "developer", "code_reviewer"),
        "code_reviewer": END,   # approved
        "finalize": END,
    },
    finish="finalize",
)
