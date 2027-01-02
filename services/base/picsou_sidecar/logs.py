"""Log hygiene shared by every sidecar: no logged value can forge a log line."""

import logging
import re
import traceback

# C0/C1 controls (CR, LF, ESC, NEL...) and the Unicode line/paragraph separators.
_LOG_UNSAFE = re.compile(r"[\x00-\x1f\x7f-\x9f\u2028\u2029]")

_HTTP_CLIENT_LOGGERS = ("httpx", "httpcore")

_URL = re.compile(r"\b[a-z][a-z0-9+.-]*://[^\s'\"<>]+", re.IGNORECASE)


def format_exception(exc_info) -> str:
    """The stack of an exception and of its causes, with the first line of each message only
    and no address in it. Below that line Playwright repeats what it was typing, a password
    included (`fill("…")`), and httpx puts the request URL in the message."""
    parts: list[str] = []
    seen: set[int] = set()
    exc = exc_info[1]
    while exc is not None and id(exc) not in seen:
        seen.add(id(exc))
        first_line = _URL.sub("<url>", str(exc).partition("\n")[0])
        stack = "".join(traceback.format_tb(exc.__traceback__))
        parts.append(f"Traceback (most recent call last):\n{stack}{type(exc).__name__}: {first_line}")
        exc = exc.__cause__ or (None if exc.__suppress_context__ else exc.__context__)
    return "\n\n".join(reversed(parts))


class SafeFormatter(logging.Formatter):
    """Escapes line breaks and control characters in the whole formatted record,
    traceback included, so a logged value cannot forge a log line, and keeps what
    an exception quotes out of it."""

    def formatException(self, ei) -> str:
        return format_exception(ei)

    def format(self, record: logging.LogRecord) -> str:
        return _LOG_UNSAFE.sub(
            lambda m: m.group().encode("unicode_escape").decode("ascii"),
            super().format(record),
        )


def safe(value: object, limit: int = 500) -> str:
    """An outside-controlled value made safe for a log line: truncated, line
    breaks and control characters replaced with '?'. SafeFormatter already
    covers the handler; this keeps the call site safe on its own."""
    text = str(value)
    if len(text) > limit:
        text = text[:limit] + "..."
    text = text.replace("\r\n", "?").replace("\n", "?")
    return _LOG_UNSAFE.sub("?", text)


def configure_logging(name: str) -> logging.Logger:
    """INFO logging through SafeFormatter, and the sidecar's own logger."""
    handler = logging.StreamHandler()
    handler.setFormatter(SafeFormatter(logging.BASIC_FORMAT))
    logging.basicConfig(level=logging.INFO, handlers=[handler])
    # For every sidecar, not at the caller's choice: httpx logs each request URL at INFO, and a
    # bank may take its session or a login parameter in the path or the query string.
    for client in _HTTP_CLIENT_LOGGERS:
        logging.getLogger(client).setLevel(logging.WARNING)
    # Uvicorn logs what a route lets through, with handlers it set up before this module loads.
    for server in logging.getLogger("uvicorn").handlers:
        if server.formatter is not None:
            server.formatter.formatException = format_exception
    return logging.getLogger(name)
