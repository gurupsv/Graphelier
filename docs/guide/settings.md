# Settings, profiles and Python

What belongs to your computer rather than to one workflow. Open **Settings** with the **Settings** button at the right of the top
row, or `Ctrl/Cmd+,`. All variables are listed in the [environment reference](../reference/environment.md).

- [Environment variables](#environment-variables)
- [Profiles](#profiles)
- [What a workflow needs in production](#what-a-workflow-needs-in-production)
- [Python](#python)
- [Appearance and other settings](#appearance-and-other-settings)
- [Updates](#updates)
- [Where Graphelier keeps its files](#where-graphelier-keeps-its-files)

## Environment variables

Variables are set in two places:

- **Settings > Profiles** is stored on this computer. A run gets the values of the [profile](#profiles) its tab runs with.
  Use it for API keys.
- **State & tools > Variables > This workflow** is saved in the project. Use it for a base URL or model that belongs to one
  workflow.

**+ Common variables…** (on Profiles, with *Default* selected) and **+ Add variable…** (on *This workflow*) offer presets for
OpenAI, Anthropic, Groq, Gemini, `LLM_MODEL` and more.

Mark a variable **secret** to mask it. Secret values are never written to the project or to exported Python, which only
read `os.environ`. *Copy .env.example* gives you the names for your own `.env`.

Graphelier does not choose settings for you: anything that needs a value is a variable you set, and unset means the provider's or
LangGraph's own default. Only the output limits of the ready-made tools, and the CodeGraph timeouts, have defaults of their
own.

## Profiles

A profile (**Settings > Profiles**) is a set of values for local runs, for example one per provider or environment. Each
tab runs with the profile chosen under *Runs with*, next to **Mock | Live**.

*Default* holds the shared list of variables and its own values. Every other profile gives each one:

- a value of its own;
- *Same as Default*, a link;
- *From shell*;
- or *Not set*, which is where a new variable starts, so nothing is inherited by accident.

*Fill from Default* links the plain variables in one click (secrets one at a time). *Copy of…* starts a profile from a
snapshot of another. *Share with all profiles* moves a profile's own variable to the shared list. *Import a .env file…* fills
a profile from a file. A profile also sets Mock or Live, the Responses API and a Python.

**Which value wins:** the workflow's own value, then the profile's, then the environment Graphelier was started from. *Effective
environment* shows the result and where each value comes from, with secrets masked. The project folder belongs to the
workflow, not to a profile.

A real run warns about required variables that are not set. The Run log and History name the profile.

## What a workflow needs in production

**Variables this workflow uses** (State & tools > Variables, below Environment) lists the variables you declared plus the keys and model
names its agents imply. Give a declared one a description, or mark it *optional*.

*Check against profile* shows for each variable whether the profile provides it, only the workflow has a default, or
production must set it. Buttons copy `.env.example`, `requirements.txt` and the `env:` block of a CI job.

## Python

Runs use a Python on your computer, version 3.11 or newer, with `langgraph` and `langchain` installed.

**Which one is used.** By default a `.venv` or `venv` in the project folder or up to four folders above it, else `python3`.
The Run tab's "Python" line says which one and why. **Settings > Python** changes it, and *Python (this tab)* under Run
options overrides it for one tab. Add interpreters by path or with *Detect*; *Verify* reads the version and whether LangGraph
and LangChain are installed. Graphelier installs nothing into them.

**Graphelier's own environment.** *Create environment and use it* makes a virtual environment in `~/.graphelier/venv`, installs Graphelier's default package list and what the
open workflow needs, and selects it. Press it again to add what another workflow needs. The output is kept in
`~/.graphelier/venv-install.log`. An environment left in `~/.relay/venv` by an earlier version is not used: create a new one
here. See [Upgrading from the earlier name](upgrading.md#before-you-start-graphelier-for-the-first-time).

> [!WARNING]
> Installing a package runs its code. Read the list first for a project you did not write.

## Appearance and other settings

- **Theme:** *Auto* (follows the system), *Light* or *Dark*.
- **Tint:** the colour of the interface: *Violet* (the standard), *Cream*, *Apricot*, *Ocean*, *Rose* or *Graphite*. Each has a
  light and a dark version.
- **Text size:** *Small*, *Medium* or *Large* (the standard). The whole interface scales.
- **Interface font:** *Inter* (the standard), the *System font*, or any other font of this computer.
- **Code font:** *IBM Plex Mono* (the standard) or any installed font whose letters all have the same width.
- **Text weight:** *Lighter*, *Standard* or *Stronger* letters.
- **Letter spacing:** *Even* (the standard) or *Crisp*, which is sharper on a standard display but has less even gaps.
- **New workflows:** default model, recursion limit and checkpointer.
- **Run:** the limit for *Auto-stop on repeats*.
- **Files:** the files Graphelier keeps for you.

*Reset fonts and text* returns to the standard fonts, weight and spacing. A font that is not installed any more is replaced
by the standard one, and the page says so. A wide font can cut off some texts in narrow places.

## Updates

Graphelier looks for a new version once a day while it is open. When there is one, the status bar says so; click the notice to
get to **Settings > General > Updates**.

- **Check now** looks at once and shows a problem if there is one. The daily check stays quiet when it fails, and tries again
  after an hour.
- **Update to …** (the installed macOS app) downloads the installer, compares it with the checksum in the release, and opens
  it. Follow its steps. Graphelier then restarts with the new version and opens the same workflows again. With unsaved changes or
  a run in progress it does not restart by itself: press **Restart now** there when you are ready.
- **Open the release page** is the way on Windows and Linux, and for a program you built yourself.
- **Check for a new version once a day** turns the daily check on or off. `GRAPHLR_UPDATE_CHECK=0` turns it off as well.

Only released versions are offered, not betas. What a check sends is in [Safety and privacy](safety.md#update-checks).

## Where Graphelier keeps its files

Settings, the tool library, the history of unsaved workflows and Graphelier's Python environment live in `~/.graphelier` on
every system (on Windows `~` is your user folder). `GRAPHLR_CONFIG_DIR` can move the settings elsewhere
([reference](../reference/environment.md#graphelier-and-its-runner)).

> [!WARNING]
> `~/.graphelier/settings.json` holds your API keys as plain text, readable only by you. Do not print, paste or share it. Use
> `graphlr --show-settings` ([where the command is](../reference/command-line.md#where-the-command-is)), or *Export without
> secrets* on the settings page.

The shell tool refuses commands that name this folder, and the file tools refuse to touch Graphelier's `settings.json`. This is a
guard rail, not a sandbox.

If you used an earlier version of Graphelier, its settings folder is moved here when the window first opens. The steps,
and what to do when both folders have data, are in [Upgrading from the earlier name](upgrading.md#before-you-start-graphelier-for-the-first-time).

Going back to an earlier version means renaming the folder back. Older settings files are rewritten in the current format
at the next save; keys this version does not know are kept.
