"""Hands-free listening: is this utterance for Freefall?

The desktop app keeps the microphone open and sends each spoken utterance
(found by its voice detector) with `hands_free: true`. Speech in a room is
mostly not for the computer, so an utterance starts a task only when:

- it begins (or ends) with a wake word: "Jarvis, open Firefox", "okay
  Freefall scroll down", "open my email, Jarvis"; the wake word is removed;
- or it comes within the follow-up window after Freefall last spoke or
  asked something, so a conversation needs no wake word every time.

The wake word alone ("Jarvis?") opens the follow-up window and Freefall says
it is listening. "Stop" is handled before this, with or without a wake word.
"""

from __future__ import annotations

import re

DEFAULT_WAKE_WORDS = ("jarvis", "freefall", "free fall", "hey computer")
FOLLOW_UP_S = 30.0
# Words people put before a wake word: "hey Jarvis", "okay Freefall".
_LEAD = {"hey", "hi", "hello", "ok", "okay", "yo", "please", "so", "and"}
_WORD = re.compile(r"[\w']+", re.UNICODE)


def _words(text: str) -> list[str]:
    return _WORD.findall(text.lower())


def _close(a: str, b: str) -> bool:
    """Equal, or one letter off for words of 5+ letters ("narvis", "jervis",
    "jarvs" for "jarvis"): speech-to-text often slips on names."""
    if a == b:
        return True
    if min(len(a), len(b)) < 5 or abs(len(a) - len(b)) > 1:
        return False
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i] + [0] * len(b)
        for j, cb in enumerate(b, 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb))
        prev = cur
    return prev[-1] <= 1


def _match(words: list[str], wake: list[str]) -> bool:
    return len(words) == len(wake) and all(_close(w, k) for w, k in zip(words, wake))


def addressed(text: str, wake_words=DEFAULT_WAKE_WORDS, follow_up: bool = False) -> str | None:
    """The request in `text` when it is for Freefall, "" for the wake word
    alone, None when it is not for Freefall (nothing is started)."""
    raw = text.strip()
    words = _words(raw)
    if not words:
        return None
    for wake in sorted({w.strip().lower() for w in wake_words if w and w.strip()}, key=len, reverse=True):
        wake_seq = _words(wake)
        n = len(wake_seq)
        if not n:
            continue
        # At the start, after at most two lead words ("hey", "okay so").
        for start in range(0, min(3, len(words) - n + 1)):
            if _match(words[start : start + n], wake_seq) and all(w in _LEAD for w in words[:start]):
                return _after(raw, start + n)
        # At the end: "open Firefox, Jarvis".
        if len(words) > n and _match(words[-n:], wake_seq):
            return _before(raw, len(words) - n)
    if follow_up:
        return raw
    return None


def _after(raw: str, k: int) -> str:
    """`raw` without its first `k` words and the punctuation after them."""
    spans = list(_WORD.finditer(raw))
    if k >= len(spans):
        return ""
    return raw[spans[k].start() :].strip(" ,.!?;:-")


def _before(raw: str, k: int) -> str:
    spans = list(_WORD.finditer(raw))
    return raw[: spans[k].start()].strip(" ,.!?;:-")


_YES = {"yes", "yeah", "yep", "yup", "sure", "ok", "okay", "allow", "confirm", "correct", "go", "do"}
_NO = {"no", "nope", "don't", "dont", "cancel", "deny", "never", "wait"}


def yes_no(text: str) -> bool | None:
    """A spoken answer to "Should I ...? Say yes or no": True, False, or None
    when it is neither ("yes, go ahead", "no, don't" count; a sentence that
    only contains "no" somewhere does not)."""
    words = _words(text)
    if not words or len(words) > 6:
        return None
    if words[0] in _NO or "don't" in words or "dont" in words:
        return False
    if words[0] in _YES or words[:2] in (["go", "ahead"], ["do", "it"]):
        return True
    return None


def looks_hallucinated(text: str) -> bool:
    """Speech-to-text on unclear audio repeats one sentence over and over
    ("open your email. open your email. ..."): not something a person said."""
    parts = [s.strip().lower() for s in re.split(r"[.!?,;、。，！？]+", text) if s.strip()]
    if len(parts) >= 3:
        most = max(parts.count(s) for s in set(parts))
        if most >= 3 and most * 2 >= len(parts):
            return True
    words = _words(text)
    # The same word four times in a row ("hello hello hello hello").
    if any(len(set(words[i : i + 4])) == 1 for i in range(len(words) - 3)):
        return True
    # The same three-word phrase three times ("a lot of water that's in the
    # water ... in the water that's in the water"): unclear audio, looping.
    # A person repeats themselves inside a longer request ("I only want one
    # Brave ... I only want one to remain"); a hallucination is mostly loop.
    grams = [tuple(words[i : i + 3]) for i in range(len(words) - 2)]
    most = max((grams.count(g) for g in set(grams)), default=0)
    return most >= 3 and most * 3 >= 0.3 * len(words)


# Without the wake word, only request-sized speech counts: a long talk to
# someone else in the room is not a task.
FOLLOW_UP_MAX_WORDS = 80
_SLEEP = ("stop listening", "go to sleep", "that's all", "thats all", "goodbye", "good bye")


def is_sleep(text: str) -> bool:
    """"Stop listening", "go to sleep": end the conversation (the wake word
    starts a new one)."""
    t = " ".join(_words(text))
    return any(p in t for p in _SLEEP) and len(t.split()) <= 6


def request_sized(text: str) -> bool:
    return len(_words(text)) <= FOLLOW_UP_MAX_WORDS
