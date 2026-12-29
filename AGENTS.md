# Agent Instructions

Soma Render is a free and open source path tracer for the GPU, written in Rust and Slang. It is extensible with Slang, and graphics researchers are its first users.

Best Current Practice (BCP) 14 defines the key words in the next paragraph.

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in BCP 14 [RFC2119] [RFC8174] when, and only when, they appear in all capitals, as shown here.

## Hard Rules

1. **Documentation changes with the code, once.** In the same change as the code, the agent MUST update every document that the change makes false, including any design document of a component that the change alters, because the next agent builds on it. It finds those statements by searching for the names that the change touches, and it sets the Date field of each touched document that has one.

   The agent MUST NOT mirror a fact into several documents, because the copies diverge. It states the fact once and cites that place. A change also removes the text that it makes redundant, and documents stay lean under Section 3.8 of the writing guide.
2. **Documentation follows the writing guide.** The agent MUST write every document and all rustdoc documentation in accordance with `docs/writing-documentation.md` (the writing guide) and `docs/avoiding-claudelish.md`, because readers depend on their conventions. A README also follows `docs/writing-readmes.md`.
3. **Rust code follows the coding standard.** The agent MUST write all Rust code in accordance with `docs/rust-coding-standards.md` (the coding standard), because a reviewer rejects code that breaks it. Before writing Rust, the agent reads the sections that its Section 1.2 names.
4. **Deterministic checks belong to tools.** The agent MUST leave every check that a tool can perform to that tool, and MUST NOT ask another agent to review for it, because a reviewer misses what a tool reports every time.

   An agent that checks by hand something a tool could check adds the tool check in the same change, or proposes it in its report. A new rule that a tool can check goes into the tool configuration (Section 16 of the coding standard, Section 3.5 of the writing guide).
5. **Comments follow the writing guide.** Rust source contains only API documentation on public items, `# Safety` sections, and `// SAFETY:` comments, and never a `TODO` or a `FIXME` (Section 7.2 of the writing guide). In the `justfile`, the scripts, and the configuration files, the only comments are text addressed to a human, such as help and usage text.
6. **Lint exceptions use `#[expect]`.** The agent MUST record every lint exception as `#[expect(lint, reason = "...")]` on the narrowest scope and MUST NOT use `#[allow]`, because an `#[allow]` hides the lint silently after it goes stale. No agent weakens the lint or tool configuration to make a check pass (LINT-1 and LINT-2 of the coding standard).
7. **Soundness and security by default.** When two approaches are otherwise comparable, the agent MUST choose the sounder and more secure one and say so in its report, because unsound or insecure code that works is rarely revisited.

   The workspace denies `unsafe_code`. A crate that needs it records the reason in its design document first (Section 4.4 of the coding standard). No file contains a secret, and no workflow reads one.

   A continuous integration (CI) workflow MUST verify the SHA-256 checksum of every file that its own steps download, when upstream publishes one, and MUST stop before it uses a file whose checksum differs, because a tampered file runs with the permissions of the job. A workflow pins every action to a full commit SHA and grants its token read access only.
8. **Every action is a `just` recipe.** Every command, build step, and check is a recipe with a help comment in the root `justfile`, which is one flat file with `[group]` attributes and no `just` modules. The agent invokes no script under `scripts/` directly when a recipe wraps it. Every shell script starts with `#!/usr/bin/env bash` and `set -euo pipefail`, and all shell is `shellcheck`-clean.
9. **No attribution.** No commit, pull request, issue, or file contains a generated-by line, a `Co-Authored-By` trailer, or a link to an agent session.
10. **No extra documentation.** The agent writes no document beyond `README.md`, `AGENTS.md`, `CLAUDE.md`, and the `docs/` tree. A design document goes in `docs/design/` and a research document in `docs/research/`. The agent adds another README only when the owner asks for one.
11. **Work in a worktree.** Files change only in a git worktree under `.worktrees/`, never in the main checkout. Branches are named `feature/<short-description>`, lowercase and hyphenated. The agent commits and pushes its branch without asking, opens no pull request, and never force-pushes.

    The agent MUST run `just merge` only after the CI run for the last commit of the branch concluded `success` with every job succeeded, because a merge without that result can put a failing commit on `main`. The agent also waits until the GPU tests pass as `DEC-22` of `docs/design/architecture.md` requires. `just merge` pushes `main`, and the agent MAY push `main` itself when that push did not happen.
12. **Canadian English and ASCII punctuation.** All prose, including API documentation, commit messages, and recipe help text, uses Canadian English spelling and ASCII punctuation (Section 8 of the writing guide).
13. **Consult the references before inventing a pattern.** Before it uses a design pattern or makes a design choice that the coding standard does not cover, the agent MUST look the topic up in `docs/rust-references.md` (its Section 1.1 gives the steps), read the sources from the highest tier down, and extend the standard in the same change (its Section 16), because a reviewer cannot check code against a rule that does not exist.
14. **Code cites no project document.** The agent MUST NOT cite, in a code file, a Markdown file under `docs/`, a section of one, or a rule identifier that one defines, such as `LINT-1`, because a reader of a published crate does not see the documents. This covers API documentation, comments, `reason` strings, error and panic messages, help and usage text, and configuration files.

    Code also MUST NOT hold project history wording, such as "this version" or a milestone, and it MUST state a reason in plain words where a citation would have carried it. `check-doc-references` finds the citations, and history wording stays a judgement rule.

## Project Status

As of 2026-12-29, the workspace holds three unpublished crates. The library `soma-render` has the scene model in its modules `math` and `scene`, and `GpuContext` in its module `gpu`. Its module `render` has two kernels, which render the whole image or a region. The debug kernel renders the debug channels and the solid, wireframe, and occlusion views. The path tracing kernel renders matte, glossy, metal, and glass surfaces in RGB or spectral colour, lit by sphere, rectangle, distant, and dome lights and by emitting surfaces. Glass absorbs light, and in spectral colour it also has dispersion. A dome light can have an OpenEXR or Radiance HDR image. Both kernels draw their samples from Sobol sequences. The module `render` translates materials whose inputs are constants or a checkerboard, and it can replace the checkerboard node with a type from a Slang file of the user, which the module `node` takes. The module `output` writes the result to an EXR file, and a preview of the image or of one channel to a PNG file.

`soma-render-usd` reads USD files into the scene model. `soma-render-cli` has the tool `soma` with the commands `soma devices`, `soma check`, and `soma render`.

The checks, the git hooks, the CI workflow, the architecture and roadmap documents, the design documents for `M1` and for glass, the golden images, the Octane inventory, and the research on adaptive sampling and on studio formats exist. The owner declared `M1` finished on 2026-12-27.

These do not exist: a MaterialX reader and a release workflow. The agent MUST NOT assume that a planned crate, recipe, file, or tool exists, because code built on something absent cannot work.

A change that alters what exists updates this section in the same short form, with no inventory of tests or files. Progress goes only here, never into a design document.

## Repository Layout

| Path | Contents |
| --- | --- |
| `assets/renders/` | The picture at the top of `README.md` |
| `crates/` | One directory for each crate of the workspace |
| `crates/soma-render/slang/soma/` | The Slang sources that the library embeds |
| `crates/soma-render-cli/tests/data/golden/` | The scene of the golden images, its sky image, and the images that `just update-golden-images` writes |
| `crates/soma-render-usd/tests/data/scenes/` | The USD test scenes, with the binary forms and expected results that `just update-usd-scenes` writes |
| `crates/soma-render-usd/third-party/` | The licence texts for the OpenUSD code in `openusd` and `openusd-schemas` |
| `docs/design/architecture.md` | The goals, the architecture, the decisions of the owner, the proposals, the risks, and the open questions |
| `docs/design/roadmap.md` | The milestones, the Octane parity track, and the rework for exchangeable methods |
| `docs/design/scene-and-usd.md` | The design of the scene model and the USD reader |
| `docs/design/rendering-core.md` | The design of the kernels, colour, user nodes, image output, and the command-line tool |
| `docs/design/transmission.md` | The design of glass: refraction, dispersion, and absorption |
| `docs/images/` | The image under the render command of `README.md`, which `just update-readme-image` writes |
| `docs/research/adaptive-sampling.md` | Adaptive sampling in production renderers, its bias, and neural methods |
| `docs/research/octane-inventory.md` | The features of Octane and their proposed treatment |
| `docs/research/studio-formats.md` | The file formats and pipeline interfaces of production renderers and studios |
| `docs/writing-documentation.md` | The writing guide, for documents and API documentation |
| `docs/avoiding-claudelish.md` | The habits of machine-written prose to avoid |
| `docs/writing-readmes.md` | The rules for the root README and the README of each crate |
| `docs/rust-coding-standards.md` | The coding standard |
| `docs/rust-references.md` | The external sources behind the coding standard |
| `scripts/` | The custom checkers and the scripts that recipes run |
| `scripts/fixtures/` | The test cases of the custom checkers |
| `.claude/settings.json` | The permissions and the prose hook of Claude Code |
| `references/` | Copyrighted sources that the owner supplies, ignored by git, absent until then |

Each crate with integration tests has one test binary, `tests/<suite>/main.rs` (TEST-10 of the coding standard). A change updates this section only when it makes a row false or adds a path whose purpose its name does not tell.

## Technology Decisions

- The crates build on stable Rust only, in edition 2024 with Cargo resolver 3.
- `rust-version` in the root `Cargo.toml` declares the minimum supported Rust version (MSRV), and the section Requirements of `README.md` states it.
- Section 10 of `docs/design/architecture.md` holds the owner's decisions, among them the licence and the contribution policy. A paragraph of that document labelled `PRP-n`, and a paragraph labelled `COR-n` in `docs/design/rendering-core.md`, `SCN-n` in `docs/design/scene-and-usd.md`, or `TRN-n` in `docs/design/transmission.md`, is a proposal unless it cites a `DEC` label, and the agent MUST NOT present it as decided, because the owner has not approved it.
- `just` runs every command, and CI runs the same recipes on Linux.
- CI installs the latest version of each tool, except for the `apt` packages that build Slang, whose versions come from the Ubuntu archive.
- Nothing is published without the owner's explicit go-ahead.

Section 4 of the coding standard governs the lints and the tools.

## Development Workflow

Run `just hooks-install` once in each clone. It installs the git hooks.

1. Start from the design document that covers the change, if one exists. A new component gets its design document first, on a branch that merges before its code.
2. Make the change in a worktree with the document updates of Hard Rule 1, and fix what the checks report.
3. Commit in small commits, each with one group of related changes. The subject line is in the imperative mood and has at most 72 characters, such as `Add the configuration parser`, and the body says why.
4. Push the branch, and wait for the CI result that Hard Rule 11 requires. Every CI check is a `just` recipe, so a failure reproduces locally with the same command.
5. The agent MUST fix every review finding labelled Important before the merge, because such a finding is a defect that would reach `main`. It lists the deferred nits in its report.
6. Run `just merge BRANCH` from the main checkout. It squash-merges the branch, removes the worktree and the branch, pushes `main`, and deletes the branch on `origin`. The subject of the squash commit is that of the first commit, or the one that `--message SUBJECT` gives.

## Validating Changes

Run `just check` before every merge. It needs network access, because `cargo deny` fetches the advisory database. `just fmt` formats Rust and TOML files, and `just --list` shows the narrower recipes. `just check` leaves out `check-features`, `check-msrv`, and `coverage`, which CI runs.

`just test-gpu` runs the GPU tests that Hard Rule 11 requires, and it needs a hardware GPU. The section Requirements of `README.md` lists the tools that the first build needs.

A checker and its fixtures change together. The recipe of its self-test, such as `just check-prose-self-test`, compares the findings on the fixtures with the expected ones.

## References

- [RFC2119] Bradner, S., "Key words for use in RFCs to Indicate Requirement Levels", BCP 14, RFC 2119, March 1997, <https://www.rfc-editor.org/info/rfc2119>.
- [RFC8174] Leiba, B., "Ambiguity of Uppercase vs Lowercase in RFC 2119 Key Words", BCP 14, RFC 8174, May 2017, <https://www.rfc-editor.org/info/rfc8174>.
