# Writing READMEs

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-28 |
| Applies to | The root README, and the README of each crate once a crate has its own |

## 1. Scope

This guide governs the content, structure, examples, links, and rendering of every README. `docs/writing-documentation.md`, the writing guide, governs their language and punctuation.

Some rules matter only for a published crate, and each of them says that it applies from the first publication of a crate.

In this guide, `<owner>/<repository>` stands for the path of the repository on GitHub.

## 2. Requirements Language

### 2.1. Key Words

Best Current Practice (BCP) 14 defines the key words in this section.

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in BCP 14 [RFC2119] [RFC8174] when, and only when, they appear in all capitals, as shown here.

### 2.2. Terminology

- root README: The file `README.md` at the root of the repository, which GitHub shows as the project page.
- crate README: A file `README.md` in the package directory of a crate, such as `crates/<name>/README.md`, which Cargo packages and crates.io renders as the page of the crate.
- README: The root README or a crate README.
- first publication: The first release that publishes a crate of this repository on crates.io.
- home: The one place where a fact is stated in full.
- pointer: One sentence that names a fact and links to its home.
- alert: A block quote that starts with a marker such as `> [!WARNING]`, which GitHub and crates.io render as a highlighted box.
- status notice: The alert that states the status of the project or a crate.
- hosted API documentation: The rustdoc pages of the published crates on a website, such as docs.rs.

## 3. Readers and Purpose

RDM-1. Each README MUST answer, in this order, what its subject is, why a reader would use it, how to take the first step, and where to go next, for the reader of its kind. The reader of the root README is a visitor who decides whether the project fits a need. The reader of a crate README is a developer who decides whether to depend on the crate. A README that answers these questions out of order, or for another kind of reader, loses the reader before the first step.

The README links to other documents for reference material, such as every option of a command.

Checked by: judgement.

## 4. Where Each Fact Lives

### 4.1. Homes

RDM-2. Each fact in Table 1 MUST be stated in full in its home only. Two statements of one fact diverge, and after the first publication of a crate, the copy in its published README cannot be fixed until the next release.

Table 1. Where each fact lives.

| Fact | Home | Elsewhere |
| --- | --- | --- |
| The status of the project, such as whether anything is published and what can change | Section `Status` of the root README | From the first publication of a crate, the status notice of its crate README (Section 6.3) |
| What the renderer can do now | Section Project Status of `AGENTS.md` | The main features, in the opening paragraph of the root README |
| Every command, option, output line, diagnostic, and exit status of a command-line tool | The design document of the tool | Commands and their output as examples in `Getting Started` and `Examples` of the root README, and a link in `Documentation` |
| Minimum supported Rust version (MSRV) | `Requirements` of the root README, matching `rust-version` in the workspace manifest | None |
| Supported operating systems, the tools that the build needs, and what the tool needs when it runs | `Requirements` of the root README | The crate-level documentation of `soma-render`, because code cites no project document. From the first publication of a crate, `Requirements` of its crate README states only what differs for it |
| Licence of the project | `Licence` of the root README, matching the `license` field of the workspace manifest | The decision `DEC-1` in `docs/design/architecture.md`. From the first publication of a crate, `Licence` of its crate README |
| Whether outside contributions are accepted, and why | The decision `DEC-4` in `docs/design/architecture.md` | One sentence with a link in `Contributing` of the root README |
| The API, errors, and Cargo features of a library crate | Crate-level and item documentation of the crate | None |
| How the crates are built and why | Design documents under `docs/design/` | A link in `Documentation` of the root README |
| The subject matter that the code implements, with its sources | Research documents under `docs/research/` | A link in `Documentation` of the root README |
| The rules of the repository for contributors | `AGENTS.md` | A link in `Documentation` of the root README |
| Changes between releases | From the first publication of a crate, the GitHub release of each tag | None |

A row whose home does not exist yet applies from the change that creates the home.

### 4.2. Pointers

RDM-3. Outside its home, a document MAY state a fact of Table 1 only in the form that the Elsewhere column gives. Where that form is a pointer or a link, the document MUST NOT restate details of the fact, such as a list of options, a range, a default, a limit, or a condition. A pointer keeps the reader one click from the full fact, while a partial copy reads as complete and goes stale without notice.

This illustration shows a pointer in the section `Documentation` of the root README:

```markdown
The [command-line design](https://github.com/<owner>/<repository>/blob/main/docs/design/<name>.md) describes every command, option, output line, and exit status of the tool.
```

### 4.3. What Moves Out of a README

RDM-4. A README MUST NOT hold the list of Cargo features, API reference material, the full list of options of a command, error messages or troubleshooting steps, environment variables, or build internals. These belong in the homes of Table 1, where rustdoc checks the links and examples of API documentation and tests can check the help text of a tool. A copy in a README is checked by nothing.

Checked by: judgement, for Sections 4.1 to 4.3.

## 5. The Root README

### 5.1. Sections and Order

RDM-5. The root README MUST have the sections of Table 2, in that order, with exactly these headings, and MUST NOT add other sections. A link to a heading by its anchor breaks when the heading changes, and a reader who knows the README finds the same content in the same place after each change.

Table 2. Sections of the root README.

| Order | Heading | Presence | Content |
| --- | --- | --- | --- |
| 1 | `# <Project Name>` | Required | The title, optionally followed by the badge of Section 8.6 |
| 2 | None | Required | The opening paragraph of Section 5.2, optionally followed by the picture that RDM-34 allows |
| 3 | `## Status` | Required | The status notice of Section 5.3 |
| 4 | `## Crates` | Required when the workspace has more than one crate | The table of Section 5.4 |
| 5 | `## Requirements` | Required | The MSRV, what the first build downloads, the supported platforms, the tools and system libraries that the build needs, and what the tool needs when it runs |
| 6 | `## Getting Started` | Required | The first step of Section 5.5 |
| 7 | `## Examples` | Optional | Commands in the form that RDM-23 gives, each with the output that RDM-19 allows or the image that RDM-29 requires |
| 8 | `## Documentation` | Required | Links to the documents that Table 1 names and that exist. From the first publication of a crate, also a link to its hosted API documentation |
| 9 | `## Contributing` | Required | Which contributions are accepted, with a link to the decision that Table 1 names |
| 10 | `## Licence` | Required | The licence of the project, with a link to its text |

GitHub builds a table of contents from the headings, so the README has none of its own.

### 5.2. Opening

RDM-6. The first sentence of the root README MUST say what the project is by its category, in at most 120 characters, and the second sentence MUST say what it covers. A visitor reads the first sentence to decide whether to read on.

This illustration shows the form of the opening. The tool in it does not exist:

```markdown
Example is a command-line tool that converts tabular data between file formats. It reads CSV, JSON, and Parquet files, and it reports each record that the output format cannot hold.
```

RDM-34. The root README MAY show one picture directly under the opening paragraph, so that a visitor sees what the renderer can do. The picture MUST meet all of these conditions, because a visitor takes it as proof of that:

- Soma Render rendered it.
- It is a file under `assets/renders/`, linked by an absolute URL of the form `https://raw.githubusercontent.com/<owner>/<repository>/main/assets/renders/<name>`.
- It has alternative text as RDM-29 requires, and a caption of one sentence under it that says what it shows.

The picture needs no command and no recipe. When its scene is not in the repository, the README MUST NOT suggest that a reader can render it, because the reader would search for a file that does not exist.

### 5.3. Status

RDM-7. The section `Status` MUST hold one alert that states whether a crate or a binary is published, and what can change without notice. While the interfaces are unstable, the alert is of type `WARNING`. A visitor who expects a stable tool otherwise builds on behaviour that the next commit changes.

While the published crates are pre-releases, the alert also says so, and says that a dependent names the full pre-release version, such as `"0.2.0-alpha.1"`. Cargo matches a pre-release only from a requirement that names a pre-release, so a dependent who writes `"0.2"` gets a resolution error.

### 5.4. Crates

RDM-8. The section `Crates` MUST hold one table with one row for each crate of the workspace and the columns Crate and Use it to. The Crate column links the crate name to its source directory on GitHub, and the Use it to column has one sentence. From the first publication of a crate, its row links to its crate README, and the table gains the column API documentation, which links to the page of each published crate on the hosted API documentation.

The rows start with the crate that most visitors want, followed by the libraries, each above every library that it depends on. A test support crate comes last. A visitor scans the table top down from the product to its parts.

### 5.5. Getting Started

RDM-9. The section `Getting Started` MUST show how to obtain the project and MUST show one complete first use with its result, because a visitor who cannot try the project from the page has no way to judge whether it fits. For a command-line tool, the section shows, as commands in a `sh` block, how to build the tool from a clone and how to run it once. For a library, it shows the command that runs an example program of the repository.

From the first publication of a crate, the section also shows the command that installs the published tool, or the dependency line of the published library, with its full version.

Checked by: judgement, for Sections 5.1 to 5.5. A tool could check the headings and their order, but no configured tool does.

## 6. Crate READMEs

RDM-10 to RDM-15 apply to a crate from its first publication.

### 6.1. Sections and Order

RDM-10. A crate README MUST have the sections of Table 3, in that order, with exactly these headings, and MUST NOT add other sections. A reader who moves between the crates of this project finds the same content under the same heading on each page.

Table 3. Sections of a crate README.

| Order | Heading | Presence | Content |
| --- | --- | --- | --- |
| 1 | `# <crate-name>` | Required | The package name, exactly as in the manifest |
| 2 | None | Required | The opening paragraph of Section 6.2 |
| 3 | None | Required | The status notice of Section 6.3 |
| 4 | `## Installation` | Required | The snippet of Section 6.4 |
| 5 | `## Example` | Required | The example of Section 7 |
| 6 | `## Requirements` | Required when the crate needs more than Cargo | Pointers to what the crate needs beyond Cargo |
| 7 | `## Documentation` | Required | Links to the page of the crate on the hosted API documentation and to the root README |
| 8 | `## Licence` | Required | The licence of the crate and a link to its text |

### 6.2. Opening

RDM-11. The first sentence of a crate README MUST say what the crate is, with the meaning of the `description` field of its manifest, and the second sentence MUST say where the crate fits and which crate a reader uses instead for a different need. A reader who reaches an internal library from a search otherwise depends on the wrong crate.

### 6.3. Status Notice

RDM-12. Directly under the opening, a crate README MUST hold one alert of at most two sentences, of the type that Section 5.3 gives, which states the status of the crate and links to `https://github.com/<owner>/<repository>#status`. A reader on crates.io does not see the root README, so without the notice the reader expects a stable API.

### 6.4. Installation

RDM-13. The section `Installation` of the crate README of a library crate MUST hold a `toml` block with the dependency table that the crate is meant for and one line that names the crate with the full version of its manifest. A requirement without the full version of a pre-release fails to resolve, as Section 5.3 explains.

For a crate whose product is a binary, the section holds instead, in a `sh` block, the command that installs the tool with the full version of its manifest. A dependency snippet there would invite a use that the package does not support.

### 6.5. Content by Kind of Crate

RDM-14. A crate README MUST meet the row of Table 4 for the kind of its crate. Each kind has a different first step and a different crate that most readers want instead.

Table 4. Content of a crate README by kind of crate.

| Kind | The opening says | The example |
| --- | --- | --- |
| Command-line tool | That the package installs a tool, with the name of the tool and what it does | One command in a `sh` block, instead of a Rust program |
| Main library | What a program does with the crate | The most common task of the crate |
| Supporting library | What the crate does, and which crate most readers use instead | One task that a reader of this crate alone needs |
| Procedural macro crate | Which crate re-exports the macros, and that readers depend on that crate | One use of the main macro through that crate |
| Raw bindings to a native library | Which native library and version the crate binds, and which safe crate most readers use instead | One call that reads a version or another constant value |

### 6.6. Manifest

RDM-15. The manifest of a crate MUST set `readme = "README.md"` to its own crate README and MUST NOT inherit a `readme` field of the workspace. Cargo packages the file that the field names and crates.io renders it as the page of the crate [CARGO-MANIFEST], so an inherited root README shows every crate the same project page.

Checked by: judgement, for Sections 6.1 to 6.6. A tool could check that each packaged crate holds a `README.md` as a regular file, but no configured tool does.

## 7. Examples

### 7.1. Form

RDM-16. From the first publication of a library crate, the example of its crate README MUST be one complete program of 5 to 30 lines, counting its `use` declarations and its `main`, that performs the first task a reader of that crate needs. It MUST use `?` and MUST NOT use `unwrap` or `expect`, because readers copy the example into their programs.

RDM-17. A README example in Rust MUST NOT contain hidden lines, which start with `# `, and MUST show its `use` declarations and a `fn main() -> Result<(), Box<dyn std::error::Error>>` instead. GitHub renders a hidden line as written, so the reader sees `# ` lines that rustdoc would hide. This replaces, for README examples only, the hidden `Ok` line of Section 7.5 of the writing guide. The rule applies from the first publication of a crate, because only a crate README holds Rust code (RDM-22).

RDM-18. In every other respect, a README example in Rust MUST follow Section 7.5 of the writing guide, including `no_run` with its reason in the lead-in, never `ignore`, and the `text` block for an example that cannot compile as a doctest. Every code block of a README, in any language, has a language tag. A reader cannot tell a broken example from a correct one, so these rules keep the compiler checking it.

RDM-19. When an example or a command prints, the README SHOULD show what it prints in a `text` block after it, with a lead-in that says so, and the output MUST be what the example or command prints. A reader compares the output with the result on their own machine, so a wrong output reads as a failure.

### 7.2. Doctests

RDM-20. From the first publication of a crate, a crate whose crate README holds Rust code MUST compile that code as doctests by including the README in `src/lib.rs` in this form only:

```rust
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
```

A README example that no build compiles goes stale with the next change to the API. Rustdoc compiles every Rust block of the included file as a doctest, and the item exists only while rustdoc collects doctests.

RDM-21. A crate MUST NOT use a README as its crate-level documentation, such as with `#![doc = include_str!("../README.md")]`. The two pages serve different readers with different link forms: a README needs absolute URLs and visible example lines, while crate-level documentation needs intra-doc links and the sections of Section 7.4 of the writing guide. The checkers of that guide also do not read documentation written as a `#[doc]` attribute, so their enforced rules would become judgement rules.

RDM-22. The root README MUST NOT hold a Rust code block, because no crate includes it, so nothing compiles that code. It holds `sh`, `text`, and `toml` blocks only.

### 7.3. Commands

RDM-23. Every command in a README MUST be exact, in a `sh` block, with a lead-in that says what it does and the directory it runs from. A block of several commands MAY instead have one lead-in that names the directory, with a comment line above each command that says what it does. A section of several commands MAY name the directory once, in the lead-in of the section. An author MUST run every command that a change adds or alters before the change is done, because no tool runs README commands and a reader runs them as written.

An argument that contains a character that is special to a POSIX shell, such as `*`, `(`, or a space, is in single quotes in every command, because the shell would otherwise pass other arguments to the program.

This illustration shows the form of a block of several commands. The tool in it does not exist:

````markdown
Run these commands in any directory:

```sh
# Print the columns of a file.
example info 'monthly sales.csv'
# Convert the file to JSON.
example convert --format json 'monthly sales.csv'
```
````

Checked by: `check-doctest-attributes` reports a code block marked `ignore` in every `README.md`. From the first publication of a crate, `check-doctest` compiles and runs the Rust code of each included crate README. The presence of the include, hidden lines, example length and style, printed output, quoting, and commands are judgement rules.

## 8. Links and Rendering

### 8.1. Absolute Links

RDM-24. Every link and every image in a README MUST use an absolute `https` URL, except an in-page anchor that RDM-26 allows. crates.io resolves relative links only in limited cases, and a relative image in a README at the root of a workspace can fail to resolve [CRATESIO-MD] [CARGO-16865]. A link to a file in the repository uses the form `https://github.com/<owner>/<repository>/blob/main/<path>`, and a link to a directory the form `https://github.com/<owner>/<repository>/tree/main/<path>`.

A link to `main` shows the current code. From the first publication of a crate, the code on `main` can differ from the released version, so a fact that must match a release lives in the hosted API documentation.

### 8.2. API Documentation Links

RDM-25. A README MUST NOT link to API documentation that does not exist, such as a docs.rs page of a crate that is not published, because a reader who follows such a link finds no documentation. The change that first publishes a crate decides the host of the API documentation, and from then on a README links to the API documentation of that crate at that host. A README MAY link to the crates.io page and the API documentation of a crate in the change that publishes it, before the release makes the links resolve.

### 8.3. In-Page Anchors

RDM-26. A README MAY link to a heading of the same page with `#<anchor>` and to a heading of the root README with `https://github.com/<owner>/<repository>#<anchor>`. crates.io rewrites in-page links to match its own heading identifiers, so an in-page anchor works on both sites [CRATESIO-MD]. Tables 2 and 3 fix the headings, so the anchors stay stable.

### 8.4. Alerts

RDM-27. A README MUST use an alert for its status notice and MAY use one more alert, only for a fact whose omission harms the reader. GitHub and crates.io both render alerts [CRATESIO-MD], and a page with many alerts teaches the reader to skip them.

### 8.5. HTML

RDM-28. A README MUST NOT contain raw HTML. crates.io sanitizes HTML and keeps only a short list of elements [CRATESIO-MD], so an element that GitHub shows can disappear from the page of a published crate that uses the README.

### 8.6. Images and Badges

RDM-29. When a command in `Getting Started` or `Examples` writes an image or shows a window, the root README MUST show the result as an image directly under the code block of the command. Each such command is in a code block of its own. Each image MUST meet all of these conditions:

- It is a file under `docs/images/` that a `just` recipe writes with exactly the command shown, where a command can write it.
- It is linked by an absolute URL of the form `https://raw.githubusercontent.com/<owner>/<repository>/main/docs/images/<name>.png`.
- Its alternative text describes what the image shows, in one short sentence.

The README MUST NOT hold an image other than these, the picture of RDM-34, and the badge of RDM-30, and a crate README holds no image. A change that alters a shown command or its output MUST regenerate the changed images and commit them in the same change. A reader compares the result of the command with the image, so an image that another command wrote reads as a failure.

RDM-30. Only the root README MAY hold a badge, at most one, which is the status of the CI workflow at `https://github.com/<owner>/<repository>/actions/workflows/ci.yml/badge.svg`, directly under the title. A README MUST NOT load a badge from a third-party service, because a third-party image tells another host who reads the page.

Checked by: judgement, for Sections 8.1 to 8.6. A tool could check absolute URLs, raw HTML, images, badges, and that each link resolves, but no configured tool does.

## 9. What a README Never Contains

RDM-31. A README MUST NOT contain any of these items, because each goes stale with the next change, and from the first publication of a crate a published copy stays stale until the next release:

- Progress records, as Section 3.6 of the writing guide defines them. The status notice of RDM-7 states what a user can rely on now, and it is not a progress record.
- A changelog, which belongs in the GitHub release of each tag.
- API reference material, which belongs in the crate documentation.
- Marketing adjectives, such as the promotional adjectives of `docs/avoiding-claudelish.md` and `simple`, `easy`, `modern`, and `production-ready`. A README states a property as a fact the reader can check.
- The section number or rule identifier of a document under `docs/`, or the path of such a document written as text. A link by absolute URL that Table 1 allows is the one way a README names such a document, because a reader on crates.io cannot open a path.
- A path from a local machine, a `TODO`, a `FIXME`, or an attribution line.

Checked by: `check-prose` for the promotional adjectives that `scripts/prose-phrases.txt` lists, and judgement for the rest. `check-doc-references` does not read READMEs.

## 10. Language and Maintenance

RDM-32. A README MUST follow Section 8 of the writing guide and `docs/avoiding-claudelish.md`, so that every page of the project uses one spelling and ASCII punctuation and none uses the phrases that the second guide lists.

RDM-33. A change that alters a fact MUST update its home, and every pointer that the change makes false, in the same change, as Hard Rule 1 of `AGENTS.md` requires. From the first publication of a crate, versions follow two rules. A crate README ships inside its package, so each example in it that names a version of the crates MUST name the version of its package, as the API documentation does, and the change that raises that version raises the example. The root README is not packaged on its own, so each example in it MUST name the latest published version, and the change that follows a publication raises it, so that a visitor can install what the README shows.

Checked by: `check-prose` for ASCII punctuation, semicolons, the listed spellings, and the listed phrases, and `check-typos` for misspellings. The versions that RDM-33 requires are a judgement rule.

## 11. References

- [CARGO-16865] The Cargo Team, "Issue 16865", rust-lang/cargo, opened 2026-04-09, <https://github.com/rust-lang/cargo/issues/16865>.
- [CARGO-MANIFEST] The Cargo Team, "The Manifest Format", The Cargo Book, <https://doc.rust-lang.org/cargo/reference/manifest.html>.
- [CRATESIO-MD] The crates.io Team, "crates_io_markdown", source code of the crates.io Markdown renderer, <https://raw.githubusercontent.com/rust-lang/crates.io/main/crates/crates_io_markdown/src/lib.rs>.
- [RFC2119] Bradner, S., "Key words for use in RFCs to Indicate Requirement Levels", BCP 14, RFC 2119, March 1997, <https://www.rfc-editor.org/info/rfc2119>.
- [RFC8174] Leiba, B., "Ambiguity of Uppercase vs Lowercase in RFC 2119 Key Words", BCP 14, RFC 8174, May 2017, <https://www.rfc-editor.org/info/rfc8174>.
