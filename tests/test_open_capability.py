"""Linux and Windows clients that launch apps (capability `open`) get `open "Name"`
in the planner prompt, as the Mac app does; clients without it keep the app search."""

from freefall.brain.prompt import system_prompt


def test_linux_and_windows_clients_that_open_get_the_open_command():
    for platform, search in (("linux", "the app search"), ("windows", "to open Start")):
        plain = system_prompt("pixels", platform=platform)
        opening = system_prompt("pixels", platform=platform, can_open=True)
        assert 'open "Name"' not in plain
        assert 'open "Name"' in opening
        assert 'open "https://example.com"' in opening
        assert search in plain and search not in opening.split("Commands")[0] + opening.split("\n- ")[0]
        assert "copy X Y W H" not in opening, "the clipboard picture is Mac-only"


def test_guide_mode_never_offers_open():
    p = system_prompt("pixels", platform="linux", guide=True, can_open=True)
    assert 'open "Name"' not in p


def test_the_mac_prompt_is_unchanged_by_can_open():
    assert system_prompt("pixels", platform="macos", can_open=True) == system_prompt("pixels", platform="macos")
