# Writing Documentation

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-28 |
| Applies to | Every Markdown document and all API documentation in this repository |

## 1. Scope

This guide defines how the Markdown documents and the rustdoc API documentation of this repository are written. It does not cover code style, which `docs/rust-coding-standards.md` governs, or commit messages, which `AGENTS.md` governs. Two guides add to it: `docs/avoiding-claudelish.md` for all documentation, and `docs/writing-readmes.md` for every README.

Coding agents are the main readers of the Markdown documents, and they implement what a document says. An agent resolves a gap or an ambiguity by guessing, and the guess becomes code, so a document has to be unambiguous and consistent. An agent also pays for every line that it reads, so a document has to be short.

This guide also covers kinds of document that a repository may not have yet, such as a crate README. The rules for a kind of document apply from the change that adds the first one.

## 2. Requirements Language

### 2.1. Key Words

Best Current Practice (BCP) 14 defines the key words in this section.

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in BCP 14 [RFC2119] [RFC8174] when, and only when, they appear in all capitals, as shown here.

### 2.2. Terminology

Each term in this section keeps exactly this meaning in every document in the repository.

- agent: A coding agent that reads documents in this repository to plan and implement changes.
- author: Any human or agent that writes or edits a document or API documentation.
- reviewer: Any human or agent that checks a change, including its documentation, before the change is merged.
- user: A developer who depends on a crate from this repository, chooses its Cargo features, and calls its API.
- role: The party that a requirement binds, such as a crate, its build script, the user, or an agent editing the repository.
- change: One logical change to the repository, such as a commit or a single task, together with its documentation.
- design document: A document that specifies the behaviour, interfaces, and operation of a component. This repository uses the term for every specification.
- guide: A document that sets conventions for the repository, such as this one.
- standards document: A document that sets the rules that code in the repository follows, such as `docs/rust-coding-standards.md`.
- reference list: A document that lists external sources for later consultation, with a topic index, such as `docs/rust-references.md`.
- subject-matter reference: A document under `docs/research/` that states the subject matter that the code implements, such as an algorithm, a file format, or mathematics, with a citation for each claim, for an author who implements it in code.
- README: The root README, which is the file `README.md` at the root of the repository and the landing page of the project on GitHub, or a crate README, as `docs/writing-readmes.md` defines. "The README" means the root README.
- instruction file: The file `AGENTS.md`, which every agent reads before it works in the repository. The file `CLAUDE.md` contains only the line `@AGENTS.md`, which imports the instruction file.
- API documentation: The documentation comments, written with `///` for an item and `//!` for a crate or module, that rustdoc renders into the reference documentation of a crate.
- public item: An item that code outside its crate can name. The rustc lint `missing_docs` checks these items.
- doctest: A code example in API documentation that `cargo test --doc` compiles and, unless the example is marked `no_run`, runs.
- safety comment: A line comment that starts with `// SAFETY:` and sits directly above an `unsafe` block or an `unsafe impl`.
- enforced rule: A rule that a named tool or lint checks on every change.
- judgement rule: A rule that a reviewer checks, because no deterministic tool checks it.
- normative text: Text that states a requirement.
- explanatory text: Text that gives background, rationale, or tutorial material and states no requirement.

### 2.3. Using the Key Words

An author uses key words only where a requirement matters for correctness, for interoperability between components, or to limit harmful behaviour. An author MUST NOT use a key word to impose a method where the method does not matter, because agents treat every key word as binding, and a needless requirement constrains every later change.

Lowercase "must" and "should" are ordinary English and carry no requirement level. Normative text can also be written without key words.

An author MUST follow every MUST, MUST NOT, SHOULD, and SHOULD NOT in the same paragraph with the consequence of violating it. Without the consequence an agent has no basis for judging an edge case or for deciding whether an exception to a SHOULD is justified.

An author MUST write the role that a requirement binds as the subject of the sentence. A requirement in the passive voice can be read as binding any component, and two agents then implement it in two places or in none.

This example illustrates a requirement with its role and its consequence. It shows the form only and describes no existing behaviour:

```markdown
The configuration parser MUST return an error, and MUST NOT panic, when a configuration file is malformed, or else one mistyped line stops the user's whole program.
```

## 3. Document Structure

### 3.1. Design Document Skeleton

Design documents live in the directory `docs/design/`. A design document contains these sections in this order:

1. Title (REQUIRED). A level-one heading in title case.
2. Metadata (REQUIRED). A small table directly under the title with the fields Status, Date, and Applies to.
3. Scope (REQUIRED). A few sentences that say what the document specifies and what it leaves to other documents. It is Section 1, and it replaces an abstract and an introduction.
4. Requirements Language (REQUIRED when the document uses key words). The paragraph from Section 2.1, verbatim.
5. Terminology (REQUIRED when the document uses a term that neither Section 2.2 nor a cited document defines). Entries in the form `term: definition`. It MAY be a subsection of Requirements Language.
6. Body (REQUIRED). One or more numbered sections, each named for its topic.
7. Security Considerations (OPTIONAL). Only the content that Section 3.2 allows.
8. Operational Considerations (OPTIONAL). Only the content that Section 3.3 allows.
9. References (REQUIRED when the document cites an external source). Reference entries only, each cited in the text.
10. Appendices (OPTIONAL). Long examples and implementation pitfalls.

An author MUST keep this order, because agents and reviewers find content by position and heading, and they miss content in an unexpected place.

### 3.2. Security Considerations

A document has this section only when it states a real constraint that is stated nowhere else, such as a condition that a change has to preserve or a risk that remains after the mitigations. An author MUST NOT write the section to say that a topic does not apply or to repeat a requirement of the body, because an agent then reads text that changes nothing it does.

An author of a crate design considers these topics, and writes only about those with such a constraint: unsafe code and the invariants of the foreign function interface (FFI), untrusted input and file paths, build scripts, and dependencies.

### 3.3. Operational Considerations

A document has this section only when it states a real constraint on running or building the component that is stated nowhere else. Examples are an environment variable, a platform limit, and a failure whose recovery the error text does not give.

An author MUST state the default of every option, including every Cargo feature and every environment variable, where the document defines the option, because an agent that finds no default chooses one, and different agents choose differently. An author MUST make every option that enables a security check default to on, so that a user who omits a setting gets the secure behaviour.

### 3.4. Shorter Documents

Other document types use a subset of the skeleton in Section 3.1, in the same order:

| Section | Guide or standards document | Reference list | README and instruction file |
| --- | --- | --- | --- |
| Title | Required | Required | Required |
| Metadata | Required | Required | Omitted |
| Scope | Required | Required | Optional |
| Requirements Language | If key words | If key words | If key words |
| Body | Required | Required | Required |
| References | If citing | If citing | If citing |
| Every other section | Optional | Optional | Optional |

An author omits an optional section that would be empty. A subject-matter reference follows the skeleton of Section 3.7 instead.

### 3.5. Enforced and Judgement Rules

A guide or a standards document states, for each rule, the tool or lint that enforces it, or that the rule is a judgement rule. An author MUST assign every rule that a deterministic tool can check to that tool and MUST NOT leave it to a reviewer, because a reviewer misses findings that a tool reports every time.

When a tool could check a rule but no tool in the repository does yet, the document calls the rule a judgement rule until a tool covers it. In this guide, a rule that names no tool is a judgement rule.

### 3.6. Design, Not Progress

A design document describes the design and architecture of a system, and the boundaries and interactions between systems. An author MUST NOT put progress records in a design document or a README, because such records bury the design that the reader needs and go stale with the next change, while the history of the repository already holds them.

Progress records include what works and what does not as a status, what was tried, what each step or milestone added, completion dates, dated measurements, identifiers of continuous integration (CI) runs, and counts of tests.

An author MUST NOT copy into a design document what the code and the tests already hold, because the copy goes stale with the next change to the code. This covers figures from prototypes, measured values, inventories of tests, and example output or error text that a snapshot file or a golden file fixes. Output or error text appears only when it is the specification that a requirement needs.

A Tests section names only the test layers, the oracles, and what each of them catches. It lists no tests, input sets, named constants, or measured figures, because the code is the inventory.

### 3.7. Subject-Matter Reference Skeleton

A subject-matter reference gives the precise definitions, formulas, algorithms, caveats, and conventions that an author needs to implement the subject in code. It lives in the directory `docs/research/` and contains these sections in this order:

1. Title (REQUIRED). A level-one heading in title case.
2. Metadata (REQUIRED). The table that Section 3.1 defines.
3. Scope (REQUIRED). What the document covers, and what it leaves to other documents or to its sources.
4. Requirements Language (REQUIRED when the document uses key words). The paragraph from Section 2.1, verbatim.
5. Notation and Conventions (REQUIRED). Every symbol that the document uses, the terms in the form `term: definition`, and each convention on which sources differ, such as the orientation of an angle, a byte order, or an index that starts at 0 or 1.
6. Body (REQUIRED). One or more numbered sections, each named for its topic, with definitions, formulas, algorithms as numbered steps, and the caveats of each formula or algorithm, such as loss of precision near a boundary.
7. Open Questions and Unverified Claims (REQUIRED). Each question that the document leaves open, and each claim that no cited source establishes, as Section 5.5 defines.
8. References (REQUIRED). Reference entries only, in the form that Section 5.5 defines.
9. Appendices (OPTIONAL). Worked examples and tables of values.

An author MUST keep this order, for the reason that Section 3.1 gives. The Notation and Conventions section comes before the body because an implementer who misreads one convention, such as a sign, gets a formula that compiles and gives wrong results.

### 3.8. Keeping Documents Short

A needless line costs tokens in every session that reads it. These judgement rules keep documents short:

- Redundant text: A change to a document removes the text that it makes redundant.
- Length: A document that an agent has to read whole fits in one read, which is about 25,000 tokens. In a longer document, an agent can read one section alone.
- Open questions: A section of open questions or assumptions holds only open ones. The change that settles one deletes the entry, states the result where the design needs it, and corrects each citation of the entry. The number of a deleted entry is never reused.
- Decisions: An entry holds the decision, who made it, and at most one sentence of reason or a pointer. A withdrawn decision is deleted once nothing cites it, and its label is never reused.
- Milestones: The change that completes a milestone deletes its detail from the plan, because the design documents and the history of the repository hold what it delivered.

A statement that no source establishes is not a settled question. It stays until a source, a proof, or a decision closes it.

## 4. Prose

### 4.1. Narrative and Lists

Lists are for enumeration only. A list is permitted for the steps of a procedure, for term and definition entries, for field or parameter definitions, and for enumerations of concrete items such as files, options, rules, or states. Everything else is prose, in paragraphs of one to three sentences that together form one coherent point.

An author SHOULD NOT write a longer paragraph, because a long paragraph mixes several points, and the reader then has to work out which sentence each condition or reason belongs to.

An author MUST NOT use a list for rationale, design discussion, consequences, or any other connected argument. A list drops the words that connect ideas, such as "because", "unless", and "therefore", and the agent then has to guess how the items relate. Tables are permitted for comparisons across options and for summaries that state nothing a second time.

### 4.2. Sentences

Sentences are short, in the active voice, and in the present tense. An author MUST NOT write a run-on sentence, which joins independent clauses with only a comma or with a long chain of conjunctions, because the reader cannot tell which clause a condition or an exception qualifies.

### 4.3. Order of Ideas

A document states the problem before the design, and a section states the rule before the rationale. An author keeps normative text concise and apart from explanatory text, in its own paragraph or subsection, because concise normative text leaves fewer places where two statements can conflict. A subsection that holds only explanatory text says so in its first sentence.

### 4.4. Terms and Abbreviations

A document defines each new term in its Terminology section before it uses the term. An author expands an abbreviation on first use, except for universally known ones such as HTTP, TCP, and URL.

Each concept has one name across the whole repository, and that name is the industry-standard term where one exists. An author MUST NOT introduce a synonym for a concept that already has a name, because an agent reads two names as two concepts and builds two things.

### 4.5. Say It Once

An author MUST state each fact and each requirement in exactly one place and cite that place by section number elsewhere, because two statements of one fact diverge, and an agent that finds both cannot tell which one is current. This holds within a document as well as between documents.

## 5. Examples, Diagrams, and Formal Notation

### 5.1. Examples

An author adds an example where the text alone leaves a behaviour unclear, including an abnormal case where one matters. A reader can run or verify the example, and a one-line lead-in says what it shows. A behaviour that a test or a doctest already shows needs no example in a document (Section 3.6).

Code and commands go in fenced code blocks with a language tag. An example that shows a form, such as an API that does not exist yet, says in its lead-in that it is an illustration, because an agent otherwise takes the names in it as real.

This example shows a lead-in followed by a command in a fenced code block, as it appears in the Markdown source:

````markdown
This command lists the recipes in the current project:

```sh
just --list
```
````

### 5.2. Diagrams

Diagrams, in American Standard Code for Information Interchange (ASCII) text or Mermaid, and state tables supplement the prose and never replace it. When a diagram and the prose disagree, the prose is authoritative, and the reviewer treats the disagreement as a defect in the diagram.

### 5.3. Formal Notation

A format that software parses, such as a configuration file, a file that a build script reads, or the input of a code generator, has its authoritative definition in a schema or a formal grammar, such as JSON Schema or Augmented Backus-Naur Form (ABNF). The schema lives in the repository, and the prose cites it by path. The prose explains purpose and meaning that the schema cannot express.

An author MUST NOT restate a schema field by field in prose, because the restatement diverges from the schema, and an agent may then implement the prose instead of the schema.

### 5.4. Mathematical Notation

A document writes mathematics in LaTeX, as GitHub renders it in Markdown: `$...$` for inline mathematics and `$$...$$` for display mathematics. An author writes a formula in this notation, not as code or as prose, because a formula in prose hides the precedence of its operators.

Whether a formula uses this notation is a judgement rule. `check-prose` does not skip mathematics, so a semicolon or a non-ASCII character inside `$...$` is a finding. An author writes a command such as `\alpha` instead of the Greek letter.

This illustration shows an inline formula and a display formula, as they appear in the Markdown source:

```markdown
The mean of $n$ samples is $\bar{x}$, and their variance is:

$$s^2 = \frac{1}{n - 1} \sum_{i=1}^{n} (x_i - \bar{x})^2$$
```

### 5.5. Sources and Proofs in Subject-Matter References

Every non-trivial claim in a subject-matter reference cites a source. The reference entry gives the author, the title, and the year, and a URL or a Digital Object Identifier (DOI) where one exists. The citation gives a locator inside the source, such as a section, a page, or an equation number. A claim that rests only on a secondary source says so.

A subject-matter reference states results and cites their proofs. It contains no original proof in prose. A result that the project needs and that no cited source proves is either listed in the Open Questions and Unverified Claims section, or proved in a machine-checked development, such as one in Lean, that the document cites.

When the authors could not read a source in full, its reference entry says so, with what the project needs from the source. Each claim that depends on that source is marked as unverified, in the Open Questions and Unverified Claims section.

An implementer builds code on a formula in a reference document, so a claim that cannot be traced to a source becomes a defect that no test reveals. A proof in prose has no source or machine check to verify it against, while a cited proof or a machine-checked proof has one.

These are judgement rules.

## 6. Writing for Agents

### 6.1. Citable Structure

Sections are numbered so that an agent can cite them, as in "Section 4.5". Each section covers one concept. A document refers to other content by section number, never by phrases such as "see above" or "as mentioned". The instruction file and the README are the exceptions, because their headings are unnumbered and agents cite them by heading.

An author SHOULD NOT renumber or rename an existing section, because other documents cite it, and each citation then points to the wrong place. A change that renumbers a section updates every citation to it. A deleted section leaves a gap in the numbers when a later section is cited, and the change that deletes it corrects each citation of the deleted section.

### 6.2. Explicit Behaviour

An author MUST state how each role handles input outside what the document defines, because an agent left to choose tends to accept the input silently, and tolerated errors become behaviour that other components depend on.

### 6.3. Exact Identifiers

File paths, commands, identifiers, Cargo feature names, and environment variable names are written exactly, in code spans, such as `docs/writing-documentation.md`. An agent copies them as written, so a paraphrase or an altered form becomes a defect.

### 6.4. Plain Language

A document avoids humour, idiom, and metaphor, because an agent can read figurative language literally, and a human whose first language is not English can misread it.

### 6.5. Labelled Requirements

An author SHOULD label every requirement in a design document longer than about 3,000 words, because without labels a reviewer cannot check an implementation requirement by requirement, and an agent cannot cite the requirement that its change satisfies. A label is never reused for a different requirement.

A label is a prefix of capital letters and digits, a hyphen, and a number, such as `LINT-1`. A labelled requirement is a paragraph that follows a blank line and starts with its label and a full stop, plain or in bold. `check-doc-references` learns the prefix of the label from that form.

An author MUST NOT add a table or an appendix that summarizes the requirements of a document, because it states each of them a second time (Section 4.5). The one exception is Appendix A of the standards document, which is the list that agents read in place of the full rules.

## 7. API Documentation

This section governs the API documentation of every crate in the repository. Each of Sections 7.1 to 7.10 ends with a "Checked by" statement that names the tool or lint that enforces the rule, or says that the rule is a judgement rule, as Section 3.5 requires. Section 7.11 says how the checks run.

### 7.1. Audience and Plain Language

The reader of API documentation is a user who knows Rust but may know nothing about the subject of the crate. An author writes API documentation in plain English for that reader, in short sentences.

An author MUST define in a short clause, or link to a definition of, every specialist term of the subject on its first use in the documentation of each item. A reader often reaches one item from a search and reads nothing else, and a reader who does not know the term cannot use the item.

An author MUST NOT cite the design documents or any other document under `docs/`, their section numbers, or a rule identifier that a document of the repository defines, such as `LINT-1`, anywhere in code or its comments. This covers API documentation, other comments, string literals such as error messages, the help comments of recipes, the usage texts of scripts, and configuration files. Code and comments also hold no project history, such as the step or milestone that added an item.

The reader of API documentation sees the crate in its hosted documentation without the repository, so a citation points nowhere. In other code, a citation goes stale when a document is renumbered, and history says nothing about what the code does.

Checked by: `check-doc-references` for the paths and file names of documents under `docs/`, every section citation, and every rule identifier that a document under `docs/` defines. It reads the Rust, TOML, YAML, and JSON files, the `justfile`, and the files under `scripts/`. The rest is judgement.

### 7.2. Comments in Code

Rust source files in this repository contain only these comments:

- API documentation on every public item.
- A `# Safety` section on every unsafe function and every unsafe trait, whatever its visibility, as Section 7.6 defines.
- A safety comment on every `unsafe` block and every `unsafe impl`, as Section 7.6 defines.

In other files, such as the `justfile`, scripts, and configuration files, the only comments are text addressed to a human, such as the help comment of a recipe, the usage text of a script, or the description of a setting.

An author MUST NOT write any other comment in Rust source, including a line comment that explains code, a `TODO`, or a `FIXME`. The compiler does not check a comment, so a stale comment contradicts the code, and an agent that reads both tends to trust the comment.

Checked by: rustc `missing_docs` for API documentation on public items, `clippy::undocumented_unsafe_blocks` for safety comments, and `check-rust-comments` for the absence of other comments in Rust source.

Among the items that are not public, `check-rust-comments` reports a `///` comment without a `# Safety` heading only on these:

- An item with a restricted visibility, such as `pub(crate)`.
- A function, constant, static, type alias, trait, or module without `pub` that is outside every brace.

For every other item that is not public, such as a private structure, and for the comments in other files, the rule is a judgement rule.

### 7.3. Shape of an Item's Documentation

The API documentation of an item starts with a one-line summary sentence, then a blank line, then the body. The summary sentence says what the item does. The first paragraph of the body says when to use the item.

An author MUST keep the summary to one sentence in its own paragraph, because rustdoc shows the first paragraph in module listings and search results, and a long or vague first paragraph hides what the item is for.

The body uses these standard sections, in this order, and omits a section that has nothing to say:

1. `# Examples`: the examples that Section 7.5 defines.
2. `# Errors`: the conditions that Section 7.6 defines.
3. `# Panics`: the conditions that Section 7.6 defines.
4. `# Safety`: the contract that Section 7.6 defines.
5. `# Platform support`: the platforms or backends on which the item is unavailable or behaves differently, as Section 7.8 defines.

An author MUST use these headings exactly, as level-one headings, each at most once and in this order, and MUST NOT add any other heading, of any level, such as `# Failures`. Readers and the Clippy lints of Section 7.6 look for the standard names, and with other headings a reader has to read every heading to find the contract. These heading rules do not apply to crate-level and module-level documentation, which is written with `//!`.

This illustration shows the shape. The names in it are examples of the form and do not describe an existing API:

````rust
impl Version {
    /// Parses a version number written as three numbers and two full stops.
    ///
    /// Use this when the version comes from text, such as a command-line
    /// argument. The three numbers are the major, minor, and patch numbers
    /// of semantic versioning, as in `1.4.2`. To build a version from its
    /// numbers instead, use [`Version::new`].
    ///
    /// # Examples
    ///
    /// ```
    /// # use example_crate::Version;
    /// let version = Version::parse("1.4.2")?;
    /// assert_eq!(version.to_string(), "1.4.2");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] when the text does not hold exactly three
    /// numbers, or when a number does not fit in a `u64`.
    pub fn parse(text: &str) -> Result<Version, ParseError> {
        parse_version(text)
    }
}
````

Checked by: `check-doc-headings` for the headings in the `///` documentation of every item, and `clippy::unnecessary_safety_doc` for a `# Safety` section on a safe item. The summary sentence and the first paragraph are judgement rules.

### 7.4. Crate-Level and Module-Level Documentation

Every crate has crate-level documentation, written with `//!` at the top of `src/lib.rs`. It contains, in this order:

1. A summary sentence that says what the crate does.
2. A paragraph that says where the crate fits among the crates of this repository and when to use it instead of a sibling crate.
3. A complete example of the most common task, written as Section 7.5 defines.
4. A `# Features` section, as Section 7.8 defines.
5. A `# Platform support` section that lists the supported platforms and backends.
6. When the crate links to a native library, a section that says how the crate finds or builds that library, or a link to the crate that does.

Every public module has module-level documentation, written with `//!` at the top of the module file. It says what the module groups together and when a user goes to it, and it links to the module's main items.

An author MUST write crate-level documentation with this content, because it is the first page a user sees in the hosted documentation, and a user who cannot tell from it which crate to use picks one by trial.

Checked by: `rustdoc::missing_crate_level_docs` for the presence of crate-level documentation, rustc `missing_docs` for the presence of documentation on public modules, and `check-feature-docs` for the presence of the `# Features` section in every library. The rest of the content is a judgement rule.

### 7.5. Examples and Doctests

An author SHOULD give every public item an example that shows why a user calls it, not only how, because without an example a user has to infer the intended use from the signature alone. An author MAY link to the example of a related item instead of repeating it.

Every example is a doctest. An author MUST write an example of a fallible call with the `?` operator and MUST NOT use `unwrap` or `expect` in it, because users copy examples into their programs, and a copied `unwrap` turns a recoverable error into a panic.

An example that uses `?` ends with a hidden line that returns `Ok`, such as `# Ok::<(), Box<dyn std::error::Error>>(())`. No example has a visible `fn main`. Hidden lines, which start with `# `, hold only setup that does not help the reader, such as `use` declarations.

When an example needs something that exists only when the example runs, such as a display, a network service, a file, or a shared library that the dynamic loader must find, an author MUST mark the example `no_run` and MUST NOT mark it `ignore`. Rustdoc still compiles and links a `no_run` example, so a renamed or removed item breaks the build. An `ignore` example is never compiled and becomes wrong without any warning.

The lead-in sentence of the example states the reason, such as "This example writes a file, so it is compiled but not run."

The one exception is an example that cannot compile as a doctest, such as a call of a procedural macro that resolves a path against the directory of the Rust file that calls it. An author MAY write such an example as a `text` block and MUST state the reason in its lead-in sentence, because a doctest of it would fail on every build. A compiled example of the same use, such as an example program, SHOULD exist, because nothing checks the `text` block.

A code block that is not Rust names its language, such as `toml`, `sh`, or `text`, because rustdoc compiles a code block with no language tag as Rust.

Checked by these tools:

- `cargo test --doc` compiles every doctest and runs every doctest not marked `no_run`. `cargo nextest run` does not run doctests.
- `rustdoc::invalid_rust_codeblocks` and `rustdoc::invalid_codeblock_attributes` report malformed blocks and misspelled attributes.
- `clippy::needless_doctest_main` rejects a visible `fn main` without a return type. For a `fn main` that returns a type, the rule is a judgement rule.
- `check-doctest-attributes` reports a code block marked `ignore` or with an attribute that starts with `ignore-`, in Rust files and in every `README.md`.

These are judgement rules: whether each public item has an example, the use of `?` and the style of example code, because no tool lints the code inside a doctest, and whether the lead-in of a `no_run` example or a `text` block states a correct reason.

### 7.6. Errors, Panics, and Safety

These sections state the contract of an item:

- `# Errors`: Every public function that returns `Result` lists each condition that produces an error and the error type or variant that reports it, as an intra-doc link.
- `# Panics`: Every public function that can panic lists each condition that causes the panic.
- `# Safety`: Every unsafe function and every unsafe trait, whatever its visibility, lists each condition that the caller, or the implementer of the trait, must uphold. The section says that breaking any of the conditions is undefined behaviour.

A function that can stop the process on purpose, such as a function that calls `std::process::abort`, states this in a paragraph of the body of its documentation.

The paragraph begins with the word "Aborts". It states each condition under which the process aborts, that the process aborts instead of returning an error, and what it writes before it aborts. An author MUST NOT give the abort a heading of its own, or `check-doc-headings` fails.

When every call of a crate into a foreign library can abort for the same reason, the crate-level documentation states that general case once, in a paragraph that begins with "Aborts". A function then carries its own paragraph only when the abort has been observed for its call, because a reader who reaches that function from a search does not read the crate page.

A safety comment sits directly above every `unsafe` block and every `unsafe impl`. It names each condition that the unsafe operation requires, citing the `# Safety` section of the function it calls or the documented contract of the foreign API, and states why each condition holds at that point in the code. It does not restate what the code does.

An author MUST write these sections and comments with this content. A caller who does not know an error or panic condition cannot handle it, and a caller or maintainer who does not know a safety condition can cause undefined behaviour that no test detects.

This illustration shows a safety comment. The names in it are examples of the form:

```rust
// SAFETY: `index` is less than `self.entries.len()`, because the loop runs
// over `0..self.entries.len()` and nothing in its body changes the length.
// `get_unchecked` requires exactly that.
let entry = unsafe { self.entries.get_unchecked(index) };
```

Checked by: `clippy::missing_errors_doc` and `clippy::missing_panics_doc` for the presence of `# Errors` and `# Panics`, `clippy::missing_safety_doc` for the presence of `# Safety` on public unsafe functions, and `clippy::undocumented_unsafe_blocks` for the presence of safety comments.

The statement of an abort, the `# Safety` section on a private unsafe function and on an unsafe trait, and the content of every section and safety comment are judgement rules. The repository leaves the Clippy option `check-private-items` off (Section 4.3 of the standards document).

### 7.7. Intra-Doc Links

Every mention of an item, whether from the same crate, the standard library, or a dependency, is an intra-doc link, such as ``[`Session`]``. An author MUST link every mentioned item, because the reader of one item's documentation needs a single click to reach every type it names. A web address is written in angle brackets, such as `<https://www.rust-lang.org>`, so that rustdoc renders it as a link.

Checked by: `rustdoc::broken_intra_doc_links`, `rustdoc::private_intra_doc_links`, and `rustdoc::bare_urls`. `clippy::doc_markdown` reports identifiers written outside code spans. Whether a mention in a code span is also a link is a judgement rule.

### 7.8. Cargo Features and Platform Support

The `# Features` section of the crate-level documentation lists every Cargo feature of the crate, with whether it is on by default and what it enables. It names each feature in a code span. A crate that has no features still has the section, and the section says so.

An item that exists only when a feature is enabled says so in its body, in the form "Available only with the `example-feature` feature." The name `example-feature` is an illustration and names no planned feature. An author MUST document every feature this way, because a user who cannot find what a feature does enables features by trial.

An item that is unavailable or behaves differently on a platform or a backend has a `# Platform support` section that names each such platform or backend and the difference.

Checked by: `check-feature-docs`, which reads the features of each library from `cargo metadata`. It reports these cases:

- A library whose crate-level documentation has no `# Features` section.
- A feature other than `default` that the section does not name in a code span.
- A code span in the section that looks like a feature name but names no feature of the package.

What the section says about each feature, the sentence on an item that needs a feature, and the content of each `# Platform support` section are judgement rules.

### 7.9. README and Crate Documentation

The README describes the project as a whole, and crate-level documentation is the API reference of one crate. Each fact lives in one of the two places, and the other links to it. An author MUST NOT copy API reference material into the README, because rustdoc does not check the copy, so it diverges from the code.

The root README holds no Rust code, because no crate includes it, so nothing would compile the code (RDM-22 of `docs/writing-readmes.md`). From the first publication of a crate, the Rust code of its crate README is compiled as doctests, as RDM-20 of that guide specifies.

Checked by: `check-prose` for the language of a README, and, from the first publication of a crate, `cargo test --doc` for the Rust code of its crate README. The absence of Rust code in the root README and the division of content are judgement rules.

### 7.10. Language in API Documentation

The rules of Section 8 apply to the prose of API documentation. Code spans and code examples are exempt. The section headings in Sections 7.3 and 7.4 keep their standard names and are exempt from the title-case rule.

Checked by: `check-prose`, for the same rules as in Markdown. The other rules of Section 8 are judgement rules.

### 7.11. Running the Checks

The "Checked by" statements of Sections 7.1 to 7.10 say which part of each rule a tool enforces. The names in backticks that start with `check-` are `just` recipes, and `just check` runs every one of them. Each runs the script of the same name under `scripts/`, whose usage text says what it reads and reports. Section 4.8 of the standards document gives the commands that run the lints and the doctests.

A lint enforces a rule only when the workspace lint configuration, which the standards document defines, enables it and the checks treat its warnings as errors. Until then, the rule is a judgement rule (Section 3.5).

The checkers that read documentation read only `///` and `//!` comments. For documentation written as a `#[doc = ...]` attribute, the rules that they enforce are judgement rules. The exception is `check-doc-references`, which reads the whole text of each file.

## 8. Language and Punctuation

Prose uses Canadian English spelling, as in colour, behaviour, organize, and licence as a noun. Consistent spelling lets an agent find every occurrence of a word with a single search.

Punctuation is ASCII. Prose uses no em dashes, en dashes, or semicolons, and an author writes a hyphen, a full stop, or a joining word instead. Quotation marks are straight, never smart quotes. Code is exempt from the rule on semicolons, and non-ASCII characters appear only in code blocks and code spans where an example needs them.

Lists of three or more items take the serial comma. Headings are in title case. Dates use the International Organization for Standardization (ISO) 8601 format, such as 2026-10-30.

A citation tag has square brackets with no space, such as [RFC2119], and a matching entry in the References section. A citation of a section reads "Section 6 of [RFC2119]". A Uniform Resource Identifier (URI) in a reference entry is enclosed in angle brackets. A document may instead resolve a whole family of tags through one pointer to the reference list, as Section 18 of `docs/rust-coding-standards.md` does.

The script `scripts/check-prose` checks every Markdown file, and the `///` and `//!` documentation comments of every Rust file. It checks for these items:

- Non-ASCII characters, which include em dashes, en dashes, and smart quotes.
- A UTF-8 byte order mark.
- Semicolons.
- The non-Canadian spellings listed in `scripts/prose-wordlist.txt`.
- The phrases and patterns that Section 6 of `docs/avoiding-claudelish.md` defines.

It skips fenced code blocks and code spans, and it reports a code fence left open at the end of a file. A pre-commit hook and a Claude Code hook run it on changed files.

Spelling outside the word list, the serial comma, title case, and the citation and date formats are judgement rules.

This command checks one file:

```sh
just check-prose docs/writing-documentation.md
```

## 9. Maintenance

An author updates documentation in the same change as the code it describes, never in a later one. A document that no longer describes the code is a defect of the same severity as the code bug it would cause, because the next agent to read it implements what it says.

An author MUST NOT add a change log to a document, because the history of the repository already records every change, and a second record diverges from it. An author sets the Date field of the metadata table to the date of the last change to the document.

A reviewer checks only judgement rules, because the tools check the rest on every change. A reviewer checks these items for every change:

1. Every document and every item of API documentation that mentions the changed behaviour, files, commands, features, or configuration is updated in the same change.
2. The change removes the text that it makes redundant, repeats no fact, and follows Section 3.8.
3. Every new requirement names its role and states its consequence, and every new term is defined.
4. Every example that the change affects still runs or verifies, and every section citation still points to the intended section.
5. Every changed public item meets each judgement rule of Section 7, and every changed document those of Section 8.
6. Every changed subject-matter reference follows Sections 3.7, 5.4, and 5.5.

## 10. References

- [RFC2119] Bradner, S., "Key words for use in RFCs to Indicate Requirement Levels", BCP 14, RFC 2119, March 1997, <https://www.rfc-editor.org/info/rfc2119>.
- [RFC8174] Leiba, B., "Ambiguity of Uppercase vs Lowercase in RFC 2119 Key Words", BCP 14, RFC 8174, May 2017, <https://www.rfc-editor.org/info/rfc8174>.
