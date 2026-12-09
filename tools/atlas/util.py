"""Shared helpers: Rust-aware bracket matching and comment masking, source locations."""
import re
from pathlib import Path

# Rust text that is not code: line / block comments, raw strings (r#"…"#, br"…"), strings with escapes, char
# literals. A lifetime ('a, 'static) has no closing quote right after one char, so it stays code.
# ponytail: block comments don't nest; a nested /* /* */ */ would end early (none in connector code today).
_SKIP = r"""//[^\n]*|/\*.*?\*/|\b[bc]?r(#*)".*?"\1|"(?:\\.|[^"\\])*"|'(?:\\.[^']*|[^\\'])'"""
_SKIP_RE = re.compile(_SKIP, re.S)
_TOKEN_RE = re.compile(_SKIP + r"|(?P<open>[(\[{])|(?P<close>[)\]}])", re.S)


def balanced(text: str, open_idx: int) -> int:
    """Index of the bracket that closes text[open_idx], ignoring brackets inside comments and literals."""
    if text[open_idx] not in "([{":
        raise ValueError(f"no opening bracket at {open_idx}: {text[open_idx]!r}")
    depth = 0
    for m in _TOKEN_RE.finditer(text, open_idx):
        if m.lastgroup == "open":
            depth += 1
        elif m.lastgroup == "close":
            depth -= 1
            if not depth:
                return m.start()
    raise ValueError(f"bracket at {open_idx} is never closed")


def mask(text: str) -> str:
    """text with comments and string / char literals blanked to spaces. Newlines stay, so indices and lines match."""
    return _SKIP_RE.sub(lambda m: re.sub(r"[^\n]", " ", m.group()), text)


def line_of(text: str, idx: int) -> int:
    return text.count("\n", 0, idx) + 1


def rel(repo: Path, path: Path) -> str:
    return path.relative_to(repo).as_posix()


def src(repo: Path, path: Path, line: int) -> dict:
    return {"file": rel(repo, path), "line": line}
