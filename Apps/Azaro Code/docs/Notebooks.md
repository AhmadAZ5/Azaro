# Notebooks

The `.ipynb` plan. Zed needed a hidden flag to show notebooks and started kernels in the wrong folder, this avoids both. Back to [docs](README.md)

## v0.1 view and edit
1- any `.ipynb` opens as cells, always
2- markdown cells use the markdown preview ([Markdown.md](Markdown.md)), code cells get colours
3- saved outputs: text, stream, errors with colours, PNG plots. HTML outputs (pandas tables) show their text version
4- add, delete, move cells, change type
5- saving keeps the same indent and key order, an untouched notebook saves with zero diff

## v0.2 run cells
1- Jupyter kernel over its ZeroMQ protocol, Python first
2- the kernel starts in the notebook's folder, never the file path (Zed's os error 267 bug)
3- PySpark works here for free, it's a Python kernel

## Not planned
widgets, plotly HTML plots (need a browser engine, kills the RAM goal)
