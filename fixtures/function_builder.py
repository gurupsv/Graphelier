"""Order processing: the graph is built inside a function with module-level constants."""
from typing import TypedDict

from langgraph.graph import END, START, StateGraph

CHECK = "check_stock"
SHIP = "ship_order"
BACKORDER = "backorder"


class OrderState(TypedDict, total=False):
    in_stock: bool
    express: bool


def check_stock(state: OrderState) -> dict:
    return {"in_stock": True}


def ship_order(state: OrderState) -> dict:
    return {}


def backorder(state: OrderState) -> dict:
    return {}


def stock_router(state: OrderState) -> str:
    if state["in_stock"]:
        return "yes"
    return "no"


def build_graph():
    g = StateGraph(OrderState)
    g.add_node(CHECK, check_stock)
    g.add_node(SHIP, ship_order)
    g.add_node(BACKORDER, backorder)
    g.add_edge(START, CHECK)
    g.add_conditional_edges(CHECK, stock_router, {"yes": SHIP, "no": BACKORDER})
    g.add_edge(SHIP, END)
    g.add_edge(BACKORDER, END)
    return g.compile()


app = build_graph()
