# Links Explorer (Dioxus + pdf.js)

Interactive visualization for discovering links across:
- a paper (PDF)
- documentation files/directories
- code directory

Clicking paper text keeps the existing sentence-extraction flow as a simple action for testing agent behavior.

## Configuration

Create `links.toml` at repository top level. All paths are filesystem paths, relative to `links.toml`.

```toml
[paper]
path = "./paper.pdf"

[documentation]
paths = ["./docs", "./README.md"]

[code]
dir = "./src"

[results]
base_dir = "results"
text_filename = "paper.txt"
index_filename = "paper.index.json"
```

## Behavior

- Paper is loaded from `paper.path` (server-side read, sent to browser as blob URL).
- Documentation files are collected from each entry in `documentation.paths` (file or directory).
- Code files are collected recursively from `code.dir`.
- `Write Results Files` writes sentence-extraction test outputs to `results.*` paths.

## Run

```bash
dx serve --platform web --fullstack
```

Then open the local URL.
