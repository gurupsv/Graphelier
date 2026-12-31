# Python syntax highlighting

Status: built (both phases).

## 1. Answer

Yes, with no new dependency and no change to the importer, exporter, project format or runtime. egui's `TextEdit` accepts
a custom layouter (colored text in an editable field), and `src/pysrc.rs` already tokenizes Python without failing on
half-typed input.

## 2. Where Python is shown today

Before phase 1 all of it was one color (`ink`) in the monospace font.

| Place | Where | Editable | Plan |
| --- | --- | --- | --- |
| Python step of a node (inline and *Expand* window) | `inspector.rs` `tool_form`, `ui_kit::long_area` | yes | phase 1 |
| Tool body in the workflow (State & tools) | `settings_view.rs` | yes | phase 1 |
| Tool body in the library (draft editor) | `toolpage.rs` `draft_editor` | yes | phase 1 |
| Classes for the parameters | `toolparams.rs` | yes | phase 1 |
| Generated Python preview | `settings_view.rs` `code_preview` | no (edits are dropped) | phase 1 |
| Fenced ```` ```python ```` block in a final output | `markdown.rs` | no | phase 2 |
| Tool diff (library against copy) | `toolpage.rs` | no | not planned: `+` / `-` own the color |
| Merge view hunks | `folder.rs` | no | not planned: hunks are fragments and may be JSON |
| One-line expressions (Update state values) | `inspector.rs` | yes | not planned |

Prompts, notes, descriptions, lists edited as lines and run data are not Python and stay as they are. `mono: true` does
not mean "Python" (`text_list` uses it for lists), so highlighting is asked for explicitly.

## 3. Decision: how to tokenize

| Option | For | Against |
| --- | --- | --- |
| **A. `pysrc::lex` and a small classifier (recommended)** | no dependency, already tested against broken input, colors follow the tints | f-string interiors stay one color |
| B. `egui_extras::syntax_highlighting` | ready-made, has caching | new dependency; its themes are separate from Graphelier's tints and contrast tests |
| C. `syntect` | full grammar | large dependency, grammar and theme files; against "keep the app dependency-light" |
| D. A second lexer written for highlighting | could keep comments and f-string parts | two Python lexers to keep in step |

## 4. Design

### 4.1 `src/highlight.rs` (new)

```
classify(src) -> Vec<(Range<usize>, Class)>      pure, no egui
layouter(font) -> FnMut(..) -> Arc<Galley>       for TextEdit::layouter; colors from theme::pal()
```

`Class` is `Keyword`, `String`, `Number`, `Comment`, `Definition`, `Decorator`; everything else is plain.

* Strings (`Tok::Str`, `Tok::RawStr`) and numbers (`Tok::Num`) come straight from token spans, prefixes included.
* `Tok::Name` is a keyword from a fixed list (`True`, `False`, `None` colored as numbers), or a `Definition` when the
  token before it is `def` or `class`, or a `Decorator` when `@` starts the line.
* **Comments:** `lex` drops them, so take them from the gaps between token spans. A gap holds only blanks, line breaks,
  backslash continuations and comments (a `#` inside a string is inside the string's span), so a `#` in a gap always
  starts a comment that runs to the end of the line. `lex` itself does not change.

`src/pysrc.rs` stays free of other modules; `highlight` -> `pysrc`, `theme`.

### 4.2 Widgets

* `kit::code_area` and `kit::long_code_area` next to `area` / `long_area`; `expanded_window` takes the same choice.
* The layouter must reproduce egui's default one except for the colors, or the cursor and selection drift:
  `keep_trailing_whitespace`, the wrap width it is given, and `line_height` = row height +
  `extra_text_line_spacing` (see `text_edit/builder.rs` in egui 0.38.1).
* Color only, never weight or size, so the text takes the same space as today with any user font.
* The preview keeps its `TextEdit` (select and copy keep working) and gets the same layouter.

### 4.3 Cost

egui calls the layouter every frame. Keep the classified spans in an `egui::util::cache::FrameCache` keyed by the text,
and build the `LayoutJob` from them each frame, so a change of tint or appearance applies at once. egui already caches the
laid out galley. Above 1,000,000 bytes draw plain text.

Measured (release build, 334,037-byte module generated from `workflows/dev_pipeline.relay.json`): classify 6 ms; a frame
with the field 1.04 ms highlighted against 0.04 ms plain; the first frame 47 ms against 25 ms. The first guess of
100,000 bytes left that module's preview uncolored.

### 4.4 Colors

Reuse roles that `theme.rs` already checks for 4.5:1 on `panel` (the text field background) in every tint, light and
dark. No new fields in `Colors`.

| Class | Color |
| --- | --- |
| Keyword | `blue_text` |
| String | `success` |
| Number, `True`, `False`, `None` | `amber_text` |
| Comment | `muted`, italic |
| Definition, decorator | `primary` |
| Everything else | `ink` |

`primary` is not used for keywords: in Graphite it is nearly the same grey as `muted`, so keywords would read as
comments. In the blue tints (Ocean, Cream) `primary` and `blue_text` are close; check those by eye and, if a name after
`def` does not stand out, leave it `ink`.

No on / off setting in phase 1.

## 5. Phases

1. `highlight.rs`, the two widgets, the four editors and the preview.
2. Fenced `python` / `py` / `python3` blocks in the final output (any case): `markdown::Block::Code` keeps the fence's
   language word, and `highlight::label_job` colours the label. Other blocks stay plain.

## 6. Tests

* `highlight`: each class; `#` inside a string; comment after code inside brackets; triple-quoted and prefixed strings;
  unterminated strings; non-ASCII names; the odd inputs of `pysrc`'s never-panics test. Spans are in order, do not
  overlap and fall on character boundaries.
* `job(..).text` equals the source exactly (the cursor depends on it).
* `ui_tests`: typing into a highlighted field still changes the value; the *Expand* window still works.
* `theme` contrast test: already covers the colors.

## 7. Documents to update when built

`AGENTS.md` file map (`doc_check` requires it), `docs/agents/ui.md`, `docs/USER_FEATURES.md`, the guide page that
describes the Python step and tools, `CHANGELOG.md`.

## 8. Not included

Completion, error squiggles, line numbers, bracket matching, auto-indent. Related and separate: in these fields Tab
inserts a tab character (egui's behaviour) while the generated code is indented with spaces; Python rejects some mixes
of the two. Worth its own look; not verified here.
