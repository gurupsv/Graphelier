# First steps

Do this once, after you start Graphelier for the first time. At the end, an example workflow has run offline and then with
a real model. Steps 1 to 4 need no API key.

You need Graphelier itself first: see [Get Graphelier](install.md#get-graphelier). macOS is the tested platform.

- [1. Install Python](#1-install-python)
- [2. Start Graphelier](#2-start-graphelier)
- [3. Set up the virtual environment](#3-set-up-the-virtual-environment)
- [4. Run an example offline](#4-run-an-example-offline)
- [5. Set your API key and other variables](#5-set-your-api-key-and-other-variables)
- [6. Run with a real model](#6-run-with-a-real-model)
- [If something fails](#if-something-fails)

## 1. Install Python

Workflows run in Python **3.11 or newer**. Check what you have:

```bash
python3 --version
```

If it is older, or the command is not found, install a newer Python from [python.org](https://www.python.org/downloads/) or
with Homebrew (`brew install python@3.13`). The `python3` that comes with macOS can be too old.

## 2. Start Graphelier

Open the app, or run `cargo run --release` in the source folder if you build it yourself. An unsigned download shows a
warning the first time: [how to open it](install.md#download-it).

On the first start you get an empty workflow. Set up Python before you run anything.

## 3. Set up the virtual environment

A virtual environment is a private folder of Python packages, so nothing changes in your system Python. Graphelier can
make one for you:

1. Press **Settings** (`Ctrl/Cmd+,`) and choose **Python**.
2. Read the package list under **Graphelier's environment**. Installing a package runs its code.
3. Press **Create environment and use it**. It needs a network connection.
4. Wait for **The packages are installed.**

The environment is `~/.graphelier/venv`, and the profile you have selected now uses it. The list holds LangGraph,
LangChain, SQLite checkpoints and the Anthropic and OpenAI packages.

Graphelier looks for Python 3.11 or newer on your `PATH` and where Homebrew and MacPorts put it. If it picks none, or the
wrong one (for example with pyenv or conda), type the full path in **Python to create it with** before you press the button.

### Or use your own environment

Do this instead if you keep one environment for each project. In the folder of your project:

```bash
python3 -m venv .venv
```

```bash
.venv/bin/python -m pip install "langgraph>=1.2,<2" "langchain>=1.5,<2" "langgraph-checkpoint-sqlite>=3,<4" langchain-anthropic
```

Replace `langchain-anthropic` with the package of your provider, if it is another. Use a Python 3.11 or newer for the first
command, such as `python3.13`. On Windows, the interpreter is
`.venv\Scripts\python.exe`.

With **Settings > Python** on **Auto**, Graphelier finds `.venv` or `venv` in the workflow's folder or up to four folders
above it. An environment anywhere else is not found: add its `bin/python` under **Add an interpreter** and select it.
Without either, runs use `python3` from `PATH`.

## 4. Run an example offline

1. On the empty canvas, click **Open an example**. It opens **WeatherHelper**, a travel planner with one agent. It is also
   under **Open** in the top row.
2. Check that the switch beside the run button says **Mock**. The mock model is offline and needs no key.
3. Press **Run workflow** (`Ctrl/Cmd+Enter`).
4. The **Run** tab shows the **Travel Planner** step finishing. Its answer starts with `[mock`.

If you see that, Graphelier and Python are set up.

## 5. Set your API key and other variables

Graphelier passes variables, such as API keys, to each run. Add keys to a profile, which is kept on your computer and not
in any project:

1. Open **Settings > Profiles**. **Default** is selected.
2. Under **Add a variable**, open **+ Common variables…** and choose **Anthropic (key)**.
3. On `ANTHROPIC_API_KEY`, press **Value** and paste your key.

The change is saved at once. **Effective environment**, at the bottom of the page, shows what a run gets, with secrets
masked.

**Using another provider?** Add its key the same way (for OpenAI, **OpenAI (key + base URL)**; untick *required* on the
rows you leave **Not set**). Then add **Default model (LLM_MODEL)** with the value `openai:<model-name>`. Go back to
**Settings > Python** and press **Install packages and use it**, so that the provider's package is there too.

**Variables in your shell.** An app started from Finder or the Dock does not see what you `export` in a shell profile
such as `~/.zshrc`. Set the value in Graphelier, or choose **Import a .env file…** on the Profiles page.

**For one workflow only**, such as a different base URL, use **State & tools > Variables > This workflow**. It is saved
with the project; values you mark secret are not.

> [!WARNING]
> Graphelier keeps your keys in `~/.graphelier/settings.json` as plain text. Do not share or paste that file.

All variables: [environment reference](../reference/environment.md).

## 6. Run with a real model

1. Check that **Runs with**, beside **Mock | Live**, names the profile that holds your key.
2. Switch to **Live**. Real models cost money, and tools really run.
3. Type a request in the box on the **Run** tab and press **Send**.

## Running outside Graphelier

A terminal does not get the variables or the environment you set up in Graphelier. From a project folder:

```bash
~/.graphelier/venv/bin/python runner/graphelier_run.py run graphelier.workflow.json --mock
```

Drop `--mock` for a real model, after you `export` the key in that terminal. See
[Running without Graphelier](projects.md#running-without-graphelier).

## If something fails

| What you see | Fix |
| --- | --- |
| `ModuleNotFoundError: No module named 'langchain_core'` (or `langgraph`) | The run uses a Python without the packages. Do [step 3](#3-set-up-the-virtual-environment), then check **The open workflow would run with** on **Settings > Python**. |
| `… is older than Python 3.11` | Do [step 1](#1-install-python), then type the new interpreter's path in **Python to create it with**. |
| `The environment in … uses a Python older than 3.11` | Delete `~/.graphelier/venv` and create it again. |
| `couldn't start` followed by the Python's name | That interpreter does not exist. Choose another in **Settings > Python**. |
| **Not installed:** after you press the button | Read `~/.graphelier/venv-install.log`. |

More: [Troubleshooting](troubleshooting.md).

## Next steps

- [Your first workflow](first-workflow.md): build one yourself.
- [Settings, profiles and Python](settings.md): more about profiles and interpreters.
