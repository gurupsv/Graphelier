# Block types

Every block in the library, what it does, and where it is explained. For how the blocks fit together, see
[Building workflows](../guide/building-workflows.md).

| Block | What it does | Explained in |
| --- | --- | --- |
| **Start** / **End** | Where a run begins and ends. | [Drawing the graph](../guide/building-workflows.md#drawing-the-graph) |
| **AI agent** | A model that can use tools, with its own loop. | [AI agent](../guide/building-workflows.md#ai-agent) |
| **Model** and **Tool node** | The same loop drawn as separate blocks, so you can see and edit each part. | [The agent loop as blocks](../guide/building-workflows.md#the-agent-loop-as-blocks-model-and-tool-node) |
| **Tool** | A Python step. | [Your own tools](../guide/tools.md#your-own-tools) |
| **Update state** | Sets state keys. Can also pick the next node. | [Letting a step pick the next node](../guide/building-workflows.md#letting-a-step-pick-the-next-node) |
| **Human input** | Pauses the run and asks a question. | [Human input in unattended runs](../guide/projects.md#human-input-in-unattended-runs) |
| **Conditional** | Chooses a path, by Python rules or by asking a model. | [Conditional: choosing a path](../guide/building-workflows.md#conditional-choosing-a-path) |
| **Merge** | Joins paths. | [Joining parallel branches](../guide/building-workflows.md#drawing-the-graph) |
| **Subgraph** | Runs another Graphelier project folder, or a single `.graphelier.json` file, as one step. | [Subgraph](../guide/building-workflows.md#subgraph) |

Renaming a block also renames its function in the generated code, for blocks made in Graphelier.
