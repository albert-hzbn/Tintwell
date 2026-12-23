"""Makes `phase.ipynb` with nbformat. python make.py FOLDER"""
import base64, struct, sys, zlib
import nbformat
from nbformat.v4 import new_code_cell, new_markdown_cell, new_notebook, new_output, new_raw_cell


def png(width, height):
    """A picture that is red on the left and blue on the right."""
    row = b"\0" + b"\xff\0\0" * (width // 2) + b"\0\0\xff" * (width - width // 2)
    part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", head) + part(b"IDAT", zlib.compress(row * height)) + part(b"IEND", b"")


table = "<table><tr><th></th><th>a</th></tr><tr><td>0</td><td>1</td></tr></table>"
book = new_notebook(
    metadata={"kernelspec": {"name": "python3", "display_name": "Python 3", "language": "python"}, "own": [1.0, 0.25]},
    cells=[
        new_markdown_cell("# Phase field\n\nThe **free energy** is $F = \\int f(\\phi)\\,dV$ – see:\n\n- one\n- two", id="words"),
        new_code_cell("x = 20\nprint('größe', x)\nx + 1", id="first", execution_count=3, outputs=[
            new_output("stream", name="stdout", text="größe 20\n"),
            new_output("execute_result", data={"text/plain": "21"}, execution_count=3),
        ]),
        new_code_cell("draw()", id="drawn", outputs=[
            new_output("display_data", data={"image/png": base64.b64encode(png(320, 200)).decode(), "text/plain": "<Figure>"}),
            new_output("display_data", data={"text/html": table}),
            new_output("error", ename="ValueError", evalue="no", traceback=["\x1b[31mValueError\x1b[0m: no"]),
        ]),
        new_raw_cell("as it is", id="raw"),
    ],
)
nbformat.validate(book)
nbformat.write(book, sys.argv[1] + "/phase.ipynb")
