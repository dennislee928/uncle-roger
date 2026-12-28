"""Tests for the GPT-based summarizer service (template fallback offline)."""

from app.services import summarizer as summarizer_service


def test_generate_summary_template_fallback():
    result = summarizer_service.generate_summary(
        assessment={"level": "high", "label": "significant symptoms indicated"},
        transcript="I feel very sad.",
        keywords=[{"text": "sad", "label": "ADJ"}],
    )
    assert result["ok"] is True
    assert result["data"]["summary"]
    assert result["data"]["demo"] is True
    assert "note" in result


def test_generate_summary_envelope_shape():
    result = summarizer_service.generate_summary(assessment={})
    assert set(result.keys()) == {"ok", "data", "error", "note"}
    assert result["error"] is None


def test_generate_summary_handles_missing_keys():
    # Robust to assessment/keywords with missing fields.
    result = summarizer_service.generate_summary(
        assessment={}, transcript="", keywords=[]
    )
    assert result["ok"] is True
    assert result["data"]["summary"]
