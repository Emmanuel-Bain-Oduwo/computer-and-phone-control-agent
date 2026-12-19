import sys

from freefall.live.agent import LIVE_PROMPT, live_prompt


def test_open_is_offered_only_where_the_client_opens_apps():
    assert 'open "App name"' in live_prompt(can_open=True)
    assert 'open "App name"' not in live_prompt(can_open=False)
    assert "OPEN_LINE" not in live_prompt(False) and "OPEN_LINE" not in live_prompt(True)


def test_memory_reaches_live():
    text = live_prompt(True, "I use Brave as my web browser")
    assert text.endswith("I use Brave as my web browser")
    assert "What you know about the user" not in live_prompt(True, "  ")


def test_prompt_names_this_computer():
    if sys.platform.startswith("linux"):
        assert "Linux computer" in LIVE_PROMPT and "Mac" not in LIVE_PROMPT.split(".")[0]
        assert "press ctrl+a" in LIVE_PROMPT
