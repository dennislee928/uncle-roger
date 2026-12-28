"""Tests for the spaCy NLP keyword extraction service."""

from app.services import nlp as nlp_service


def test_extract_keywords_returns_list():
    result = nlp_service.extract_keywords("I feel anxious and cannot sleep in Berlin.")
    assert isinstance(result, list)
    for item in result:
        assert set(item.keys()) == {"text", "label"}
        assert item["text"]


def test_extract_keywords_empty():
    assert nlp_service.extract_keywords("") == []


def test_extract_keywords_fallback_deterministic():
    # Rule-based fallback path (used when spaCy model absent).
    result = nlp_service.extract_keywords("Hello World from New York")
    assert isinstance(result, list)
    assert len(result) > 0
