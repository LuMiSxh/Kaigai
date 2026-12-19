from benchmark_text import contains_artifact, contains_repetition, normalize


def test_normalize_ignores_case_and_punctuation() -> None:
    assert normalize("Thank-you!") == "thankyou"


def test_artifact_detects_embedded_outro() -> None:
    assert contains_artifact("Actual line. Thanks for watching!")


def test_repetition_detects_repeated_words() -> None:
    assert contains_repetition("yeah yeah yeah yeah yeah")


def test_repetition_keeps_normal_sentence() -> None:
    assert not contains_repetition("this is a normal translated sentence")
