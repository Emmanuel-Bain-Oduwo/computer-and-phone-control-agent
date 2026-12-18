"""The desktop app's long memory: earlier tasks keep their steps, do not
expire during the session, survive a restart (context-history.jsonl), and
reach the next task's prompt, so "continue" needs no explaining."""

import json
from types import SimpleNamespace

from freefall.brain.prompt import build_context
from freefall.config import Config
from freefall.server.session import Session, history_hint


def _session(tmp_path, **cfg):
    s = Session(
        Config(
            provider="fake:demo",
            decider="fake",
            data_dir=str(tmp_path),
            context_file=True,
            task_history=30,
            history_ttl_s=0,
            history_steps=25,
            **cfg,
        )
    )
    s.mode = "drive"
    return s


def test_tasks_keep_their_steps_survive_a_restart_and_never_expire(tmp_path):
    s = _session(tmp_path)
    assert s.memory == "", "no Memory entries yet: long memory still keeps the work"
    t = SimpleNamespace(title="build the Kemirix hospital questionnaire", id=1)
    s.user_tasks.add(1)
    steps = [f'type #{i} "question {i}"' for i in range(40)]
    s.remember(t, "added 3 questions; beds question next", steps=steps)
    s.clock.now = lambda: 10**9  # much later in the same session: still there (ttl 0)
    rows = s.history
    assert rows and rows[0][0] == t.title
    assert "beds question next" in rows[0][1] and 'type #39 "question 39"' in rows[0][1]
    assert 'type #14 "question 14"' not in rows[0][1], "only the last 25 steps are kept"
    line = json.loads((tmp_path / "context-history.jsonl").read_text().splitlines()[0])
    assert line["request"] == t.title and line["user"] is True
    # A new session (the app restarted) continues from it.
    again = _session(tmp_path)
    again.load_long_memory()
    hint = history_hint(again.history)
    assert "Kemirix hospital questionnaire" in hint and "beds question next" in hint


def test_without_long_memory_the_old_rules_hold(tmp_path):
    s = Session(Config(provider="fake:demo", decider="fake", data_dir=str(tmp_path)))
    s.remember(SimpleNamespace(title="x", id=1), "done", steps=["click 1 1"])
    assert s.history == [], "Memory off and no long memory: nothing is kept"
    assert not (tmp_path / "context-history.jsonl").exists()


def test_the_model_sees_more_steps_of_a_long_task():
    frame = SimpleNamespace(width=100, height=100, display=None, t=0.0)
    confirmed = [f"click {i} {i}" for i in range(50)]
    short = build_context(task="t", frame=frame, turn=1, max_turns=40, held="none", confirmed=confirmed, feedback=[])
    long = build_context(
        task="t", frame=frame, turn=1, max_turns=40, held="none", confirmed=confirmed, feedback=[], steps_in_context=40
    )
    assert "click 20 20" not in short and "click 20 20" in long
    assert "Earlier steps of this task: 10 more" in long
