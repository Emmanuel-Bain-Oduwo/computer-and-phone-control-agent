from freefall.audio.wake import addressed


def test_a_wake_word_at_the_start_or_end_is_removed():
    assert addressed("Jarvis, open Firefox.") == "open Firefox"
    assert addressed("Hey Jarvis open my email") == "open my email"
    assert addressed("okay so Freefall, scroll down") == "scroll down"
    assert addressed("Free fall: go to GitHub") == "go to GitHub"
    assert addressed("open the downloads folder, Jarvis") == "open the downloads folder"


def test_speech_without_the_wake_word_is_not_for_freefall():
    assert addressed("can you pass me the plates") is None
    assert addressed("I watched a film about Jarvis yesterday") is None
    assert addressed("") is None
    assert addressed("   ...  ") is None


def test_the_wake_word_alone_and_follow_ups():
    assert addressed("Jarvis?") == ""
    assert addressed("hey jarvis") == ""
    assert addressed("the second one", follow_up=True) == "the second one"
    assert addressed("Jarvis, the second one", follow_up=True) == "the second one"


def test_custom_wake_words():
    assert addressed("Computer, open Files", wake_words=["computer"]) == "open Files"
    assert addressed("Jarvis, open Files", wake_words=["computer"]) is None


def test_speech_to_text_slips_on_the_name_still_wake_it():
    assert addressed("Narvis, open brain") == "open brain"
    assert addressed("Jervis open Brave") == "open Brave"
    assert addressed("Service, open Brave") is None, "two letters off is another word"
    assert addressed("Javis") == "", "one letter missing"
