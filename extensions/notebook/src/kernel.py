"""Runs the cells of a notebook. Each line on standard input is a question in JSON, and each line on standard
output says what happened. It uses IPython if that is installed, and does well without."""

import ast, base64, builtins, io, json, linecache, os, queue, signal, sys, threading, traceback, types

out = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
questions = os.fdopen(os.dup(0), "r", encoding="utf-8", newline="\n")
lock = threading.RLock()
waiting = []  # Text that was printed: its stream and its parts.
current = None  # The cell that runs.


def send(**message):
    with lock:
        flush()
        out.write(json.dumps(message, default=str) + "\n")
        out.flush()


def flush():
    """Sends what was printed. Not every bit on its own, or much of it would take long."""
    with lock:
        while waiting:
            name, parts = waiting.pop(0)
            output = {"output_type": "stream", "name": name, "text": "".join(parts)}
            out.write(json.dumps({"kind": "output", "cell": current, "output": output}) + "\n")
        out.flush()


def printed(name, text):
    with lock:
        if waiting and waiting[-1][0] == name:
            waiting[-1][1].append(text)
        else:
            waiting.append((name, [text]))
        if sum(len(part) for _, parts in waiting for part in parts[-1:]) > 1 << 16 or len(waiting[-1][1]) > 5000:
            flush()


class Stream(io.TextIOBase):
    encoding, errors = "utf-8", "replace"

    def __init__(self, name, number):
        self.name, self.number = name, number

    def write(self, text):
        if not isinstance(text, str):
            raise TypeError(f"write() argument must be str, not {type(text).__name__}")
        if text:
            printed(self.name, text)
        return len(text)

    def flush(self):
        flush()

    def fileno(self):
        return self.number

    def writable(self):
        return True

    def isatty(self):
        return False


def follow(number, name):
    """Other programs and libraries in C write to the real streams."""
    reader, writer = os.pipe()
    os.dup2(writer, number, inheritable=True)
    os.close(writer)

    def read():
        with os.fdopen(reader, "r", encoding="utf-8", errors="replace", newline="", buffering=1) as lines:
            for line in lines:
                printed(name, line)

    threading.Thread(target=read, daemon=True).start()


def tick():
    while True:
        threading.Event().wait(0.05)
        flush()


# What is asked, by the thread that waits for it.
todo = queue.Queue()
OWN = sys._getframe().f_code.co_filename
is_running = False


def listen():
    for line in questions:
        question = json.loads(line)
        if question["kind"] != "interrupt":
            todo.put(question)
        elif is_running:
            if os.name == "nt":
                import _thread

                _thread.interrupt_main()
            else:
                os.kill(os.getpid(), signal.SIGINT)
    # The editor is gone.
    os._exit(0)


def ready(data):
    """Pictures as text."""
    return {
        kind: base64.b64encode(value).decode() if isinstance(value, (bytes, bytearray)) else value
        for kind, value in data.items()
        if value is not None
    }


def publish(data, metadata=None, count=None, name=None, update=False):
    output = {"output_type": "display_data" if count is None else "execute_result"}
    output.update(data=ready(data), metadata=metadata or {})
    if count is not None:
        output["execution_count"] = count
    send(kind="output", cell=current, output=output, display=name, update=update)


def failed(kind, value, lines):
    output = {"output_type": "error", "ename": kind, "evalue": value, "traceback": lines}
    send(kind="output", cell=current, output=output)


def figures(*_, **__):
    """Shows what Matplotlib has drawn."""
    plots = sys.modules.get("matplotlib.pyplot")
    for number in plots.get_fignums() if plots else []:
        figure = plots.figure(number)
        if figure.get_axes() or figure.texts or figure.images or figure.lines:
            picture = io.BytesIO()
            figure.savefig(picture, format="png", bbox_inches="tight")
            size = figure.get_size_inches() * figure.dpi
            publish({"image/png": picture.getvalue(), "text/plain": f"<Figure size {size[0]:.0f}x{size[1]:.0f}>"})
        plots.close(figure)


class Backend:
    """Makes `show` of Matplotlib put figures into the notebook. It is only made when Matplotlib asks for it."""

    name = "notebook_figures"

    @classmethod
    def find_spec(cls, name, *_):
        if name == cls.name:
            from importlib.machinery import ModuleSpec

            return ModuleSpec(name, cls)

    @staticmethod
    def create_module(_):
        return None

    @staticmethod
    def exec_module(module):
        from matplotlib.backends.backend_agg import FigureCanvasAgg
        from matplotlib.backend_bases import FigureManagerBase

        module.FigureCanvas, module.FigureManager = FigureCanvasAgg, FigureManagerBase
        module.show = figures


def with_ipython(space):
    from IPython.core.displayhook import DisplayHook
    from IPython.core.displaypub import DisplayPublisher
    from IPython.core.interactiveshell import InteractiveShell
    from traitlets import Type
    from traitlets.config import Config

    class Publisher(DisplayPublisher):
        def publish(self, data, metadata=None, *_, transient=None, update=False, **__):
            publish(data, metadata, name=(transient or {}).get("display_id"), update=update)

        def clear_output(self, wait=False):
            send(kind="clear", cell=current, wait=wait)

    class Hook(DisplayHook):
        def write_output_prompt(self):
            pass

        def write_format_data(self, data, metadata=None):
            publish(data, metadata, self.prompt_count)

        def finish_displayhook(self):
            pass

    class Shell(InteractiveShell):
        displayhook_class = Type(Hook)
        display_pub_class = Type(Publisher)

        def enable_gui(self, gui=None):
            pass

        def enable_matplotlib(self, gui=None):
            return "inline", os.environ["MPLBACKEND"]

        def _showtraceback(self, kind, value, lines):
            failed(kind.__name__, str(value), lines)

        def system(self, command):
            self.user_ns["_exit_code"] = os.system(command)

    settings = Config({"HistoryManager": {"enabled": False}, "InteractiveShell": {"colors": "NoColor"}})
    shell = Shell.instance(config=settings, user_module=space, user_ns=space.__dict__)

    def run(code, count):
        shell.execution_count = count
        return shell.run_cell(code, store_history=True).success

    return run


def display(*things, **_):
    for thing in things:
        publish(looks(thing))


def looks(thing):
    """How something shows itself."""
    data = {}
    if not isinstance(thing, type):
        for kind, name in (
            ("image/png", "_repr_png_"),
            ("image/jpeg", "_repr_jpeg_"),
            ("image/svg+xml", "_repr_svg_"),
            ("text/html", "_repr_html_"),
            ("text/markdown", "_repr_markdown_"),
            ("text/latex", "_repr_latex_"),
        ):
            try:
                shown = getattr(thing, name)()
                data[kind] = shown[0] if isinstance(shown, tuple) else shown
            except Exception:
                pass
    if isinstance(thing, (dict, list, tuple, set)):
        import pprint

        data["text/plain"] = pprint.pformat(thing, width=100, sort_dicts=False)
    else:
        data["text/plain"] = repr(thing)
    return data


def without_ipython(space):
    builtins.display = display

    def prepared(code):
        """Does what is most common of the commands that only IPython knows."""
        try:
            ast.parse(code)
            return code
        except SyntaxError:
            pass
        lines = []
        for line in code.split("\n"):
            bare = line.lstrip()
            start = line[: len(line) - len(bare)]
            if bare.startswith("!"):
                line = f"{start}(__import__('os').system({bare[1:]!r}), None)[1]"
            elif bare.startswith("%pip "):
                line = f"{start}__import__('subprocess').call([__import__('sys').executable, '-m', *{bare[1:].split()!r}]);"
            elif bare.startswith("%matplotlib"):
                line = f"{start}pass"
            elif bare.startswith("%"):
                line = f"{start}raise RuntimeError('Commands with % need IPython: pip install ipython')"
            lines.append(line)
        return "\n".join(lines)

    def run(code, count):
        name = f"<cell {count}>"
        try:
            code = prepared(code)
            linecache.cache[name] = (len(code), None, [line + "\n" for line in code.split("\n")], name)
            tree = ast.parse(code, name)
            last = tree.body.pop() if tree.body and isinstance(tree.body[-1], ast.Expr) else None
            # As in Jupyter, a semicolon at the end means that the value does not matter.
            is_shown = not code.rstrip().endswith(";")
            exec(compile(tree, name, "exec"), space.__dict__)
            if last is not None:
                value = eval(compile(ast.Expression(last.value), name, "eval"), space.__dict__)
                if value is not None and is_shown:
                    space.__dict__["_"] = value
                    publish(looks(value), count=count)
            return True
        except BaseException as error:
            # Only the part in the notebook.
            trace = error.__traceback__
            while trace is not None and trace.tb_frame.f_code.co_filename == OWN:
                trace = trace.tb_next
            lines = traceback.format_exception(type(error), error, trace)
            failed(type(error).__name__, str(error), "".join(lines).rstrip("\n").split("\n"))
            return False

    return run


def main():
    global current, is_running
    # So that `input()` ends at once, and nobody else reads the questions.
    nothing = os.open(os.devnull, os.O_RDONLY)
    os.dup2(nothing, 0)
    os.close(nothing)
    follow(1, "stdout")
    follow(2, "stderr")
    sys.stdout, sys.stderr = Stream("stdout", 1), Stream("stderr", 2)

    def ask(*_, **__):
        raise RuntimeError("input() does not work in this notebook")

    builtins.input = ask
    threading.Thread(target=listen, daemon=True).start()
    threading.Thread(target=tick, daemon=True).start()
    sys.meta_path.append(Backend)
    os.environ["MPLBACKEND"] = f"module://{Backend.name}"
    sys.argv = [""]
    if "" not in sys.path:
        sys.path.insert(0, "")
    # What the cells define.
    space = types.ModuleType("__main__")
    space.__dict__["__builtins__"] = builtins
    sys.modules["__main__"] = space
    try:
        run, has_ipython = with_ipython(space), True
    except ImportError:
        run, has_ipython = without_ipython(space), False
    send(kind="ready", version=sys.version.split()[0], path=sys.executable, ipython=has_ipython)
    count = 0
    while True:
        try:
            question = todo.get()
            current, count = question["cell"], count + 1
            send(kind="started", cell=current, count=count)
            fine = False
            is_running = True
            try:
                fine = run(question["code"], count)
                figures()
            finally:
                is_running = False
        except KeyboardInterrupt:
            pass
        except BaseException as error:
            failed(type(error).__name__, str(error), [f"{type(error).__name__}: {error}"])
            fine = False
        if current is not None:
            # What other programs wrote last is still on its way.
            threading.Event().wait(0.01)
            send(kind="done", cell=current, fine=bool(fine))
            current = None


main()
