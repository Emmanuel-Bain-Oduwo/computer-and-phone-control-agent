"""Hands-free in the brain session: steering a running task by voice, spoken
yes/no for a confirmation, the wake word, and ignoring unclear speech."""

import asyncio
import time
from types import SimpleNamespace
from unittest.mock import AsyncMock

from freefall.config import Config
from freefall.server.session import Session


def _session():
    s = Session(Config(provider="fake:demo", decider="fake", wake_words=["jarvis"]))
    s.emit = AsyncMock()
    s.start = AsyncMock()
    s.stop = AsyncMock()
    return s


def _heard(s, text):
    asyncio.run(s.listen(b"", transcript=text, hands_free=True))


def test_speech_while_a_task_runs_steers_it_without_the_wake_word():
    s = _session()
    running = SimpleNamespace(transcript=[], feedback=[])
    running.add_utterance = running.transcript.append
    s.planning = running
    _heard(s, "no, use my work Gmail")
    assert running.transcript == ["no, use my work Gmail"]
    assert "work Gmail" in running.feedback[0]
    s.start.assert_not_awaited()


def test_a_pending_confirmation_takes_a_spoken_okay():
    s = _session()
    answers = {}
    s.resolve = lambda key, value: answers.update({key: value})
    s.pending_confirm = "k1"
    _heard(s, "Okay, go ahead.")
    assert answers == {"k1": True}
    s.pending_confirm = "k2"
    _heard(s, "Jarvis, no")
    assert answers["k2"] is False


def test_the_wake_word_starts_a_task_other_speech_does_not():
    s = _session()
    _heard(s, "pass me the plates")
    s.start.assert_not_awaited()
    _heard(s, "Jarvis, open Brave")
    s.start.assert_awaited_once()
    assert s.start.await_args.args[0] == "open Brave"


def test_unclear_audio_echoes_are_ignored():
    s = _session()
    _heard(s, "Jarvis, open your email. " * 10)
    s.start.assert_not_awaited()


def test_after_freefall_asks_a_question_the_answer_needs_no_wake_word_for_minutes():
    s = _session()
    s.follow_up_until = time.monotonic() + 300
    _heard(s, "done, continue")
    s.start.assert_awaited_once()


def test_once_woken_the_conversation_needs_no_wake_word():
    s = _session()
    _heard(s, "Jarvis, open Brave and go to GitHub")
    _heard(s, "go to the last repo")
    _heard(s, "open the issues")
    assert [c.args[0] for c in s.start.await_args_list] == [
        "open Brave and go to GitHub",
        "go to the last repo",
        "open the issues",
    ]


def test_stop_listening_ends_the_conversation_and_long_talk_needs_the_wake_word():
    s = _session()
    _heard(s, "Jarvis, open Brave")
    _heard(s, "so bro I told Jarvis to open GitHub and it opened the repository but now I am talking to it " * 5)
    assert len(s.start.await_args_list) == 1, "a long talk to someone else is not a task"
    _heard(s, "stop listening")
    _heard(s, "go to the last repo")
    assert len(s.start.await_args_list) == 1, "asleep until the wake word"
    _heard(s, "Jarvis, go to the last repo")
    assert s.start.await_args.args[0] == "go to the last repo"


def test_a_real_request_of_forty_words_still_counts():
    s = _session()
    _heard(s, "Jarvis, open Brave")
    _heard(
        s,
        "You have opened many tabs. I only want one Brave to be opened. Remove the others. I only want one to "
        "remain. You have opened very many Braves. I only want one to remain open on my screen please.",
    )
    assert len(s.start.await_args_list) == 2
