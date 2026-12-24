# Avoiding Claudelish

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-24 |
| Applies to | Every Markdown document and all API documentation in this repository |

## 1. Scope

This guide sets the rules that keep Claudelish, the recognizable prose habits of large language models (LLMs), out of this repository. It adds to the writing guide, which prevails where the two disagree. A reader who meets these habits stops trusting the text, and then skims it or rechecks its facts.

The guide judges the text and never its author. A reviewer reports the phrase and its rewrite and does not guess at authorship.

## 2. Requirements Language

### 2.1. Key Words

Best Current Practice (BCP) 14 defines the key words in this section.

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "NOT RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in BCP 14 [RFC2119] [RFC8174] when, and only when, they appear in all capitals, as shown here.

### 2.2. Terminology

This guide uses the terms of Section 2.2 of the writing guide, such as author and reviewer, and adds these:

- Claudelish: Prose whose recurring habits of vocabulary, sentence construction, structure, formatting, or tone mark it as unedited output of an LLM.
- tell: One such habit, such as a marker word or a list item that opens with a bold label.
- cluster: Two or more tells in one paragraph. A cluster is a stronger sign than a single tell [WIKI-AI].
- actor: The grammatical subject that performs the action of the verb of a sentence.
- phrase check: The part of `check-prose` that searches the text for the fixed phrases and patterns of Section 6.
- writing guide: The document `docs/writing-documentation.md`.

## 3. Catalogue of Tells

Each subsection states its rules and then gives a table of tells. Every example is an illustration, and its rewrite shows the plain form. Some examples describe an invented command-line tool named `example`, and no rewrite here is a record of the behaviour of a crate.

The phrase check enforces CLD-1, CLD-2, CLD-4, CLD-5, CLD-7, CLD-8, CLD-9, CLD-10, CLD-12, and CLD-14 in part, for the phrases and patterns that Section 6 describes. The rest of each of those rules, and every other rule of this section, is a judgement rule.

### 3.1. Vocabulary

CLD-1. An author MUST NOT use the marker words, promotional adjectives, or substitutes for "is" and "has" among the fixed phrases of Section 6.2. They carry no fact, and a reader who meets them reads the sentence around them as filler. The author writes the concrete thing with a plain verb such as "is", "has", "runs", "builds", or "returns".

CLD-2. An author MUST write out in plain words the relation that agent shorthand compresses, such as `gated on`, `load-bearing`, or `byte-identical`, and name both sides of it, because a reader who does not share the shorthand has to guess the relation.

| Tell | Example | Rewrite |
| --- | --- | --- |
| Marker words | `This section delves into the intricate landscape of configuration.` | This section describes how `example` merges the configuration file with the command-line options. |
| Promotional adjectives | `example offers a powerful, seamless, and blazing fast way to convert files.` | `example convert` converts a CSV file to JSON, and it reads the file one record at a time. |
| A substitute for "is" or "has" | `Cargo.toml serves as the single source of truth for the lints.` | The root `Cargo.toml` holds the lint table that every crate inherits. |
| Claudish shorthand | `The merge is gated on CI.` | The agent runs `just merge` only after the CI run of the last commit of the branch concluded `success` with every job succeeded. |
| Claudish shorthand | `This check is load-bearing.` | Without `check-workflow-pins`, nothing reports an action that a workflow does not pin to a full commit SHA. |
| Claudish shorthand | `The two output files are byte-identical.` | `cmp` reports no difference between the two output files. |
| Filler | `It is worth noting that just fmt simply formats the code.` | `just fmt` formats the Rust and TOML files. |

### 3.2. Sentence Constructions

CLD-3. An author MUST make the actor of each sentence a person, a program, or a component that performs the action, such as the user, the recipe `just check`, Cargo, or a crate named by its package name. An abstract thing that lies, promises, or refuses, such as a check that "will not lie to you", hides which component acts and what it does.

CLD-4. An author MUST NOT frame a claim as the denial of a claim that nobody made, as in `it is not X, it is Y` or `not only X but also Y`, because the denied claim plants an idea the reader did not hold, and the reader then has to work out which of the two the document asserts. A contrast is allowed where the reader is likely to hold the wrong view, such as the belief that `just check` runs everything that CI runs.

CLD-5. An author MUST NOT append a participle phrase that comments on a sentence, such as `, highlighting its focus on safety`, because such a phrase asserts significance with no fact behind it, and a reader cannot check it. The author states a consequence or a reason as a clause of its own, joined with "so" or "because".

CLD-6. An author MUST list exactly the items that exist, because a list padded to three items for rhythm adds a claim that nothing backs, and a list cut to three drops a real item.

CLD-7. An author MUST state what is untested or unknown plainly, and what is known with its source or the condition under which it holds. A hedge such as `based on available information` or `could potentially` leaves the reader unable to tell a tested fact from a guess.

| Tell | Example | Rewrite |
| --- | --- | --- |
| Abstract thing as actor | `The check will not lie to you about a broken file.` | `example check` prints one line for each invalid record and gives exit status 1 when it finds one. |
| Denial pivot | `check-prose is not a grammar checker, it's a pattern checker.` | `check-prose` searches the text for listed characters, spellings, phrases, and patterns. It does not check grammar. |
| Trailing "-ing" analysis | `example writes the file only after the conversion succeeds, highlighting its focus on safety.` | `example convert` writes the file only after the conversion succeeds, so a failed conversion leaves an existing file as it was. |
| Reflexive rule of three | `The parser is fast, accurate, and elegant.` | The parser reads each byte of the input once. |
| Hedge | `Based on available information, larger files could potentially work.` | The tests cover files of up to 1 GiB. Larger files are untested. |

### 3.3. Paragraph and Document Structure

CLD-8. An author MUST open each document, section, and paragraph with its content and MUST end it when the content ends. An opening that announces what follows adds reading time and no fact, and a closing sentence that restates the paragraph is a second statement that can diverge from the first (Section 4.5 of the writing guide).

CLD-9. An author MUST NOT add a closing section of challenges or outlook, and MUST record limits and open questions where the document type puts them, such as the open questions of a design document. A generic closing section holds no requirement and no decision, so an agent cannot act on it.

| Tell | Example | Rewrite |
| --- | --- | --- |
| Signposting | `Let's dive into how the merge works.` | `just merge` squash-merges the branch, removes its worktree, and pushes `main`. |
| Restating summary | A paragraph about the thread pool of `example convert` that ends `In short, the thread pool keeps conversions fast.` | Delete the last sentence. |
| Formulaic closing section | `## Challenges and Future Outlook`, or `Despite these challenges, the tool is ready.` | An open question in the design document, with what decides it. |
| Overlong introduction | A README that opens with three paragraphs on why data formats matter | The README opens with what the project is, as RDM-6 of `docs/writing-readmes.md` requires. |

### 3.4. Formatting

CLD-10. An author MUST NOT open an unordered list item with a label in bold. The item is a complete sentence or a `term: definition` entry, as Section 2.2 of the writing guide shows. A bold label repeats the first words of the item, and a reader who skims the labels skips the sentences that hold the facts.

CLD-11. An author SHOULD use bold only for a warning that the reader must not miss, and SHOULD add a heading only over content that a reader would cite on its own. Bold on many phrases hides the one that matters, and a heading over each short paragraph splits one point into fragments that lack context. The name of a numbered rule, such as a Hard Rule of `AGENTS.md`, and the label of a rule in the standards document MAY be in bold, because readers cite them.

| Tell | Example | Rewrite |
| --- | --- | --- |
| Bold-label bullet | `- **Fast:** converts on a thread pool of its own.` | `example convert` runs on a thread pool of its own. |
| Too much bold | `The **parser** returns an **error** for an **empty** file.` | The parser returns an error for an empty file. |
| A heading on everything | A section with a level-three heading over each one-sentence paragraph | One section with its paragraphs in order |
| Leftovers of a chat interface | `contentReference[oaicite:1]`, or a link that ends in `utm_source=chatgpt.com` | Delete the marker, and cite the source by its plain address. |

### 3.5. Tone

CLD-12. An author MUST address the reader of the document in the neutral register of a specification and MUST NOT write to the person who asked for the text. Praise, agreement, offers of more help, and apologies are leftovers of the chat in which the text was written, and they tell the reader that nobody edited it.

CLD-13. An author MUST state the significance of a change or an item as what a user or an agent can do with it, because an inflated claim of importance gives the reader nothing to check and hides the fact that matters.

| Tell | Example | Rewrite |
| --- | --- | --- |
| Sycophantic opener | `Great question! The tool writes JSON by default.` | `example convert` writes JSON when no output format is given. |
| Chat leftover | `I hope this helps! Let me know if you would like more examples.` | Delete the sentences. |
| Apology | `Apologies for the confusion in the earlier section.` | Correct the earlier section. |
| Inflated significance | `This change is a pivotal milestone for data conversion.` | After this change, `example convert` reads CSV files with quoted fields. |

### 3.6. Content and Truthfulness

CLD-14. An author MUST give a checkable source for each claim. A claim about the world outside the repository cites a named source. A claim about the repository names the file, the recipe, the measurement, or the section that records it. Vague attribution such as `experts agree` and an unverifiable superlative give the reader nothing to check, and an agent that repeats them spreads an unsupported claim.

CLD-15. An author MUST check every identifier, command, path, option, version, number, and citation in a draft against the code or the source before the draft is done, and MUST delete what the author cannot check. A plausible name that does not exist becomes a defect when an agent copies it (Section 6.3 of the writing guide). An invented security property, such as a claim that a build script reaches no network, leads a reader to rely on protection that does not exist.

| Tell | Example | Rewrite |
| --- | --- | --- |
| Vague attribution | `It is widely known that unpinned actions are dangerous.` | A workflow pins every action to a full commit SHA, because the owner of an action can move a tag to other code. |
| Unverifiable superlative | `example is the most complete CSV converter.` | `example convert` reads CSV files that follow RFC 4180, and it returns an error for any other file. |
| Invented option | `Set EXAMPLE_THREADS=8 to change the number of threads.` | `example` reads no environment variable. The option `--threads` of `example convert` sets the number of threads. |
| Self-certification | `Every entry in this list is verified and accurate.` | Each entry names the command and the observed output. |
| Invented citation or link | A reference to an RFC number or a page that does not exist | A reference whose address the author opened |

## 4. Tells That the Writing Guide Already Rules

The writing guide has the rule for each of these tells:

| Tell | Section of the writing guide |
| --- | --- |
| Em dashes, en dashes, curly quotes, emoji, and semicolons in prose | 8, checked by `check-prose` |
| Long paragraphs, a list for an argument, or a run of short bullets | 4.1 |
| Status and diary lines in a design document | 3.6 |
| Project history in code and API documentation | 7.1 |
| Metaphor and idiom | 6.4 |
| A second name for one concept | 4.4 |
| The same fact stated twice | 4.5 |
| "see above" and "as mentioned" | 6.1 |

Wikipedia lists headings in title case as a tell [WIKI-AI]. Section 8 of the writing guide requires title case, so a reviewer does not report it.

## 6. The Phrase Check

`check-prose` runs the phrase check of this section on every file that it checks, so `just check` and the hooks that run `check-prose` run it too. A reviewer does not report a phrase or a pattern that the check reports, as Hard Rule 4 of `AGENTS.md` requires.

The check prints each hit as one line in this form, in which the hint names the tell and the plain form to write instead:

```text
path:line: phrase '<text>': <hint>
```

### 6.1. Scope and Matching

The phrase check reads the text that `check-prose` reads under Section 8 of the writing guide. It matches as follows:

- It ignores case.
- It matches a fixed phrase only where no letter, digit, or underscore touches either end. A hyphen separates words, so `byte-identical` matches as one phrase, and `gated on` does not match inside `investigated on`.
- It reads each paragraph as one line of text, with every line break and run of whitespace replaced by one space, so that a phrase that wraps is still found. A paragraph ends at a blank line, a heading, a code fence, and the start of each list item.
- It skips each list item under a heading whose title, after its section number, is References, and under every subheading of it, because the title of a cited work keeps its own words.

A document that names the phrases, such as this guide, puts each of them in a code span or a fenced code block, where the check does not look.

### 6.2. Fixed Phrases

The file `scripts/prose-phrases.txt` holds the fixed phrases, one on each line. A line in square brackets holds the hint that the check prints for each phrase below it, up to the next line in square brackets. The file groups the phrases by tell, in the order of this table:

| Group | Section |
| --- | --- |
| Marker words | 3.1 |
| Promotional adjectives | 3.1 |
| Substitutes for "is" and "has" | 3.1 |
| Claudish shorthand | 3.1 |
| Filler | 3.1 |
| Hedges | 3.2 |
| Signposting | 3.3 |
| Formulaic closings | 3.3 |
| Chat leftovers and flattery | 3.5 |
| Vague attribution | 3.6 |
| Leftovers of a chat interface | 3.4 |

An author adds a phrase under the hint of its group. A phrase above the first hint stops the check with exit status 2.

### 6.3. Patterns

`check-prose` also holds six regular expressions. The first five apply to the text of a paragraph, and the sixth applies to each line:

| Pattern | Matches | Rule |
| --- | --- | --- |
| First | A comma followed by `highlighting`, `underscoring`, `emphasizing`, `fostering`, `reinforcing`, `solidifying`, or `cementing` | CLD-5 |
| Second | `in conclusion`, `in summary`, `in short`, `to summarize`, `to sum up`, or `overall`, followed by a comma, at the start of a paragraph or a sentence | CLD-8 |
| Third | `not only` followed by `but also` with no full stop, question mark, or exclamation mark between them | CLD-4 |
| Fourth | `it is not` or `it's not` followed, with no full stop, question mark, or exclamation mark between them, by a comma and `it is` or `it's` | CLD-4 |
| Fifth | `certainly`, `of course`, `absolutely`, or `sure`, followed directly by an exclamation mark | CLD-12 |
| Sixth | A line that opens an unordered list item with `-`, `*`, or `+` followed by text in bold | CLD-10 |

### 6.4. False Positives

This table lists where a false positive is likely and how an author resolves it, and it names the words that stay off the list on purpose. The tell of a word off the list stays a judgement rule.

| Phrase or pattern | Likely false positive | Resolution |
| --- | --- | --- |
| `robust`, `robustness` | The technical term for Postel's principle of tolerant input | Name the behaviour, such as "accepts malformed input". |
| `serves as` | The sense "is used as" | Write "is used as" or "is". |
| `landscape` | The orientation of an image or a page | Name the size, such as "wider than it is tall". |
| `crucial`, `pivotal`, `testament`, `realm` | A quotation of a source | Paraphrase the quotation. |
| Fourth pattern | A sentence that corrects a view the reader is likely to hold | State the fact in two sentences, as the rewrite of the pivot in Section 3.2 does. |
| Sixth pattern | None expected | The pattern leaves ordered lists out, because the numbered Hard Rules of `AGENTS.md` open with their names in bold. |
| `underscore`, `underscores` | The character `_` in identifiers | Off the list. |
| `just` | The task runner | Off the list. |
| `easy`, `easily`, `rich` | Ordinary uses | Off the list. |
| `reflecting` | Ordinary uses, such as a value that reflects a setting | Off the list of participles. |

## 7. Revision Procedure

An author runs these steps on a draft before handing it to review, and a reviewer runs steps 2 to 9 again on every draft that it reviews. Step 1 is a tool check, and the other steps are judgement.

1. Run `just check-prose` on each changed file and fix every finding.
2. Read the first sentence of the document and of each section, and delete each one that announces, praises, or restates the title (CLD-8).
3. Read the last sentence of each paragraph, and delete it when it restates the paragraph (CLD-8).
4. Find the actor of each sentence, and replace each abstract actor with the component that acts (CLD-3).
5. For each adjective of quality or size, write the measurement or the property that it stands for, or delete it (CLD-1, CLD-13).
6. Count the items of each list and of each series in a sentence, and keep only the items that exist (CLD-6).
7. Check every identifier, command, path, option, version, number, and citation, and delete what cannot be checked (CLD-15).
8. Check each use of bold and each heading against CLD-11.
9. Where a paragraph still holds a cluster, rewrite it from its facts instead of swapping single words, because a synonym in the same sentence keeps the shape of the tell.

The phrase check finds fixed phrases and patterns only, and no tool checks a claim in a Markdown document against the code. An invented fact in plain prose therefore passes every tool, and step 7 is the only defence against it.

## 8. References

- [RFC2119] Bradner, S., "Key words for use in RFCs to Indicate Requirement Levels", BCP 14, RFC 2119, March 1997, <https://www.rfc-editor.org/info/rfc2119>.
- [RFC8174] Leiba, B., "Ambiguity of Uppercase vs Lowercase in RFC 2119 Key Words", BCP 14, RFC 8174, May 2017, <https://www.rfc-editor.org/info/rfc8174>.
- [WIKI-AI] Wikipedia, "Wikipedia:Signs of AI writing", read 2026-11-17, <https://en.wikipedia.org/wiki/Wikipedia:Signs_of_AI_writing>.
