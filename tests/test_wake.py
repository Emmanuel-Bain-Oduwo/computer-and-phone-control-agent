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


def test_spoken_yes_and_no():
    from freefall.audio.wake import yes_no

    assert yes_no("Yes.") is True and yes_no("yeah go ahead") is True and yes_no("Do it") is True
    assert yes_no("No.") is False and yes_no("no, don't") is False and yes_no("Don't do that") is False
    assert yes_no("open Brave") is None and yes_no("") is None
    assert yes_no("I think there is no reason to open this file now really") is None


def test_repeated_sentences_are_dropped_as_hallucinations():
    from freefall.audio.wake import looks_hallucinated

    assert looks_hallucinated("Jarvis, open your email. " * 12)
    assert not looks_hallucinated("Jarvis, open Brave. Then go to GitHub.")
    assert not looks_hallucinated("open Brave")


def test_comma_echoes_word_loops_sleep_and_long_talk():
    from freefall.audio.wake import is_sleep, looks_hallucinated, request_sized

    assert looks_hallucinated("I'm sorry, I'm sorry, I'm sorry, I'm sorry, I'm sorry.")
    assert looks_hallucinated("駅は、駅は、駅は、駅は、駅は、")
    assert looks_hallucinated("hello hello hello hello")
    assert not looks_hallucinated("open Brave, then GitHub, then my repositories")
    assert is_sleep("Stop listening.") and is_sleep("Jarvis, go to sleep") and not is_sleep("open the sleep tracker app")
    assert request_sized("go to the last repo")
    assert not request_sized("so bro " * 45)


def test_a_looping_phrase_is_a_hallucination():
    from freefall.audio.wake import looks_hallucinated

    assert looks_hallucinated(
        "There's a lot of water that's in the water, and there's a lot of water that's in the water that's in the water."
    )
    assert looks_hallucinated("This is a place where you can find a place where you can find a place where you can find")
    assert not looks_hallucinated("open the repo, then open the issues, then open the pull requests")
