"""Helpers that load selected Python functions from the Artisan sources via ast.

Only the requested functions are executed, with Qt and other heavy imports replaced by stubs.
The sources are never imported as modules, so PyQt6, numpy and matplotlib are not needed.
"""
import ast
import sys
import types

SRC_ROOT = '/home/user/artisan/src/artisanlib'


def _strip(node):
    """Remove decorators and annotations so the function runs without typing names."""
    for n in ast.walk(node):
        if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef)):
            n.decorator_list = []
            n.returns = None
            for a in n.args.args + n.args.kwonlyargs + n.args.posonlyargs:
                a.annotation = None
            if n.args.vararg:
                n.args.vararg.annotation = None
            if n.args.kwarg:
                n.args.kwarg.annotation = None
    return node


def _source_tree(fname):
    with open(f'{SRC_ROOT}/{fname}', encoding='utf-8') as f:
        return ast.parse(f.read(), filename=fname)


def find_class(tree, name):
    for node in tree.body:
        if isinstance(node, ast.ClassDef) and node.name == name:
            return node
    raise KeyError(name)


def exec_top_level(fname, names, ns):
    """Execute module-level functions and simple assignments listed in names."""
    tree = _source_tree(fname)
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and node.name in names:
            mod = ast.Module(body=[_strip(node)], type_ignores=[])
            exec(compile(mod, fname, 'exec'), ns)
        elif isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name) and node.target.id in names:
            mod = ast.Module(body=[node], type_ignores=[])
            exec(compile(mod, fname, 'exec'), ns)
        elif isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id in names for t in node.targets):
            mod = ast.Module(body=[node], type_ignores=[])
            exec(compile(mod, fname, 'exec'), ns)
    return ns


def class_methods(fname, classname, names, ns):
    """Return a dict name -> plain function for the given methods of a class (no class body executed)."""
    cls = find_class(_source_tree(fname), classname)
    out = {}
    for node in cls.body:
        if isinstance(node, ast.FunctionDef) and node.name in names:
            mod = ast.Module(body=[_strip(node)], type_ignores=[])
            local = {}
            exec(compile(mod, fname, 'exec'), ns, local)
            out[node.name] = local[node.name]
    missing = set(names) - set(out)
    if missing:
        raise KeyError(f'{classname}: missing methods {sorted(missing)}')
    return out


def class_body_assigns(fname, classname, ns, names):
    """Evaluate AnnAssign/Assign statements in the __init__ body of a class whose target names are in names."""
    cls = find_class(_source_tree(fname), classname)
    init = next(n for n in cls.body if isinstance(n, ast.FunctionDef) and n.name == '__init__')
    out = {}
    for node in init.body:
        if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Attribute) and node.target.attr in names:
            out[node.target.attr] = eval(compile(ast.Expression(node.value), fname, 'eval'), ns)
    return out


class Stub:
    """Permissive stand-in for Qt objects and other unused collaborators."""

    def __init__(self, *a, **k):
        pass

    def __call__(self, *a, **k):
        return Stub()

    def __getattr__(self, name):
        return Stub()


class Translate:
    @staticmethod
    def translate(ctx, text, *a, **k):
        return text


def base_namespace():
    import typing
    ns = {
        'Final': typing.Final, 'Any': typing.Any,
        'sys': sys,
        'math': __import__('math'),
        'logging': __import__('logging'),
        '_log': types.SimpleNamespace(exception=lambda *a, **k: None, error=lambda *a, **k: None),
        'QApplication': Translate,
        'Qt': Stub(),
        'QTimer': Stub(),
        'QSettings': Stub,
        'toInt': lambda v, *a: int(v),
        'toString': lambda v, *a: str(v),
        'UI_MODE': Stub(),
        'plus': Stub(),
        'pyqtSlot': lambda *a, **k: (lambda f: f),
        'override': lambda f: f,
    }
    return ns
