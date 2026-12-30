"""Ticket desk.

The functional API with `match` blocks and tasks called through plain helper functions.
"""

from langgraph.func import entrypoint, task


@task
def classify(ticket: str) -> str:
    return ticket.split()[0]


@task
def fix_bug(ticket: str) -> str:
    return f"fixed {ticket}"


@task
def look_up(ticket: str) -> str:
    return f"notes on {ticket}"


@task
def draft_answer(notes: str) -> str:
    return notes.upper()


@task
def escalate(ticket: str) -> str:
    return f"escalated {ticket}"


@task
def record(result: str) -> str:
    return result


def answer(ticket: str) -> str:
    notes = look_up(ticket).result()
    return draft_answer(notes).result()


def answer_or_escalate(ticket: str) -> str:
    if len(ticket) > 80:
        return escalate(ticket).result()
    return answer(ticket)


@entrypoint()
def ticket_desk(ticket: str) -> str:
    match classify(ticket).result():
        case "bug":
            result = fix_bug(ticket).result()
        case _:
            result = answer_or_escalate(ticket)
    return record(result).result()


app = ticket_desk
