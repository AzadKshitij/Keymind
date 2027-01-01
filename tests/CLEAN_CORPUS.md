# Clean English sentence corpus

`clean_corpus.txt` holds one clean English sentence per line: 6,699 sentences
(538,591 bytes, UTF-8, LF, ASCII only). It is used only by the rule-layer
false-positive test, so deterministic word rules are exercised on ordinary
sentences with no typos, slang or unusual vocabulary.

## Sources

Six Project Gutenberg plain-text eBooks, all public domain in the United States.
Files were fetched directly from gutenberg.org (no web scraping of copyrighted
content). Project Gutenberg License: https://www.gutenberg.org/policy/license.html

| ID | Title | Author | URL |
|----|-------|--------|-----|
| 1661 | The Adventures of Sherlock Holmes | Arthur Conan Doyle | https://www.gutenberg.org/files/1661/1661-0.txt |
| 1342 | Pride and Prejudice | Jane Austen | https://www.gutenberg.org/files/1342/1342-0.txt |
| 35 | The Time Machine | H. G. Wells | https://www.gutenberg.org/files/35/35-0.txt |
| 74 | The Adventures of Tom Sawyer | Mark Twain | https://www.gutenberg.org/files/74/74-0.txt |
| 15776 | The Economic Consequences of the Peace | John Maynard Keynes | https://www.gutenberg.org/files/15776/15776-0.txt |
| 98 | A Tale of Two Cities | Charles Dickens | https://www.gutenberg.org/files/98/98-0.txt |

Project Gutenberg notice: "This eBook is for the use of anyone anywhere in the
United States and most other parts of the world at no cost and with almost no
restrictions whatsoever. You may copy it, give it away or re-use it under the
terms of the Project Gutenberg License included with this eBook or online at
www.gutenberg.org. If you are not located in the United States, you will have
to check the laws of the country where you are located before using this eBook."

## Extraction and filter criteria

- Strip the Project Gutenberg header and footer; normalize typographic quotes
  and dashes; split into paragraphs, collapse whitespace, split into sentences.
- Keep sentences 25–200 characters, starting uppercase and ending `.`, `!` or
  `?`, using only the ASCII subset `A-Za-z0-9 ,.;:'?!()-`.
- Reject double spaces, spaced or doubled hyphens, underscores, internal
  sentence punctuation, lowercase standalone "i", all-caps multi-letter words,
  and tokens longer than 20 letters.
- Keep only sentences whose every word is in the app's 30,000-word English list
  embedded in `models/k0.kbm` (same list as the prototype `words.txt`, in
  frequency order).

## Per-book counts

| ID | Sentences |
|----|----------:|
| 1661 | 1396 |
| 1342 | 1625 |
| 35 | 715 |
| 74 | 909 |
| 15776 | 712 |
| 98 | 1342 |
| **Total** | **6699** |

The corpus is deterministic: the generator script reads the six text files and
the embedded word list and reproduces the same output byte for byte.
