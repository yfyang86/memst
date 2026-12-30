# Manuscript

`memst-yifan.tex` is the paper; `memst-yifan.pdf` is its last build.

Every table and every number in the evaluation is generated from the result
files under `benchmarks/results/`, so the text cannot drift from the data:

```bash
python manuscript/memst/make_tables.py
```

writes `tables/*.tex` (the tables) and `tables/numbers.tex` (the `\num...`
commands the prose uses). Run it after a new evaluation run, then build:

```bash
cd manuscript/memst && pdflatex memst-yifan && bibtex memst-yifan && pdflatex memst-yifan && pdflatex memst-yifan
```

It needs TeX Live with the `latex-extra`, `fonts-extra`, `science` and
`pictures` collections.

`cite.bib` holds the references. Those added in November 2026 were checked
against arXiv metadata; older entries the paper does not cite have not been
checked. `cite-2026-candidates.bib` is a reading list, not a bibliography:
its author lists are truncated.

## The second report

`../new-memst.tex` (built: `../new-memst.pdf`) covers what was built and
measured after the paper: memory in use on harder tests (rounds 6 to 15),
sessions kept inside their window, and the multi-hop search with a judge
(sprints 31 to 35). Its numbers are copied by hand from the result files
and reports, each named in a comment above its table; nothing is
generated, so after a new run the table has to be edited.

```bash
cd manuscript && pdflatex new-memst && bibtex new-memst && pdflatex new-memst && pdflatex new-memst
```

It uses `memst/cite.bib` and `new-memst.bib`. Of the entries in the
latter, the two for SAG2 and Penro Loop are as in the repository's
`NOTICE`; the others were written from memory and have not been checked
against publisher metadata.
