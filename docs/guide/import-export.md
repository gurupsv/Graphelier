# Importing and exporting Python

Graphelier opens existing LangGraph Python, lets you edit the graph, and writes the result to a new file. It never runs your
code to read it, and never changes the original.

## Opening a file

Use **Open**, drop a `.py` file on the window, or name it on the command line:

```bash
graphlr path/to/graph.py
```

See [Command line](../reference/command-line.md) for the other commands.

If a file can't be opened, a dialog explains why. Anything Graphelier can't map is listed in the *Import notes* card on the
canvas; nothing is dropped silently.

## What is understood

| In the source | On the canvas |
| --- | --- |
| `StateGraph(State)`, `MessageGraph`, `Graph`, including `self.graph`, a builder inside a function, and constants for node names | The graph. The builder with the most calls wins; others are reported. |
| `add_node("name", fn)`, `add_node(fn)`, `add_sequence([...])` | Blocks. The type is guessed from the name; docstrings Graphelier exported, such as `Name (AI agent)`, restore it. |
| `ToolNode(...)`, and a model-calling node that branches to it and is called back | *Tool node* and *Model* blocks |
| `add_edge(a, b)`, `set_entry_point`, `set_finish_point`, `START`, `END` | Edges |
| `add_edge(["a", "b"], "c")` | A *Merge* block with join edges |
| `add_conditional_edges(src, router, {...})`, `set_conditional_entry_point` | A *Conditional*. `if/elif/else` routers become editable rules; others, such as `tools_condition`, are kept as they are. |
| `Command[Literal[...]]`, `Command(goto=...)`, `Send(...)`, `add_node(..., destinations=...)` | **Dashed** edges, decided at run time. Shown, never exported. |

**Functions that share a name** are told apart as Python does: `plan` is the function visible from the line that adds the
node, `planner.plan` a method of that object's class. A function Graphelier can't find in the file, such as an imported one,
leaves the block's type to be guessed from its name.

**`Workflow(agents=[...], routes={...})` objects** are read too. Export then writes plain LangGraph.

**The functional API** (`@entrypoint` / `@task`) opens as a picture:

- every task becomes a node, named as LangGraph names it (`@task(name=..)` wins);
- dashed edges follow the calls, including branches (`if`, `match`), loops, early returns, `gather`, tasks that call tasks
  and calls through plain functions of the same file (not methods of a class);
- a task the entrypoint never calls appears without edges, with a note;
- Export writes a `StateGraph` sketch, not functional-API code.

**Not understood yet:** node names built with f-strings, comprehensions, and graphs built dynamically. They are skipped with
a warning.

## Exporting an imported graph

Export writes `<name>.graphelier.py` next to the original. If you edited nothing that reaches the code, it is an exact
copy of your file. Moving cards is not such an edit. (A custom workflow class is always converted to LangGraph.)

Where you did edit, Export patches your source instead of regenerating it:

- **Kept byte for byte:** imports, the state class, node function bodies and helpers.
- **Rewritten:** the statements that build the graph (`add_node`, `add_edge`, `add_conditional_edges` and similar), and
  routers you edited.
- **Added:** a stub function for each new node.
- **Lost:** comments between the graph-building statements.

If the graph-building code can't be edited in place, because it is one chained statement or sits inside a loop or `if`, the
original code is kept and the new graph is appended as `graphelier_app`. A Functional API file has no such code: after an
edit, the graph is written as new code, without your function bodies.

**Run** writes to the same `<name>.graphelier.py` and runs it. Where a run has to append `graphelier_app`, the file it
leaves has that addition.

## How this is checked

`tools/check_langgraph.py` compares Graphelier with LangGraph 1.x itself. For the sample files in `fixtures/`, the imported edges
equal those of `app.get_graph()`, and the exported files compile and give the same graph. Functional-API samples are
checked by task name, because LangGraph has no graph for them.
