"""Research brief.

A workflow written with LangGraph's functional API (@entrypoint / @task).
"""

from langgraph.checkpoint.memory import InMemorySaver
from langgraph.func import entrypoint, task


@task
def research(topic: str) -> str:
    """Collect notes on the topic."""
    return f"notes on {topic}"


@task(name="draft_report")
def write(notes: str) -> str:
    return notes.upper()


@task()
def review(draft: str) -> bool:
    return len(draft) > 3


@task
def archive(text: str) -> str:
    return text


@entrypoint(checkpointer=InMemorySaver())
def research_brief(topic: str) -> str:
    notes = research(topic).result()
    draft = write(notes).result()
    for _ in range(2):
        if review(draft).result():
            break
        draft = write(draft).result()
    return draft


app = research_brief
