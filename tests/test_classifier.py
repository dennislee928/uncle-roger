"""Tests for the multimodal classifier service."""

from app.services import classifier as classifier_service


def test_classify_returns_valid_assessment():
    result = classifier_service.classify(
        transcript="I feel very sad and hopeless and cannot sleep",
        image_prompt="dark, moody image",
        iterations=2,
    )
    assert result["ok"] is True
    assessment = result["data"]["assessment"]
    assert assessment["level"] in ("low", "moderate", "high")
    assert "probability" in assessment
    assert result["data"]["model_used"] in ("xgboost", "rule")


def test_classify_envelope_shape():
    result = classifier_service.classify(transcript="hello world")
    assert set(result.keys()) == {"ok", "data", "error"}
    assert result["error"] is None


def test_classify_rule_fallback(monkeypatch):
    # Disable XGBoost to force the rule-based fallback.
    monkeypatch.setattr(classifier_service, "_get_model", lambda: None)
    result = classifier_service.classify(
        transcript="I am depressed and anxious",
        image_prompt="",
    )
    assert result["ok"] is True
    assert result["data"]["assessment"]["model"] == "rule"


def test_classify_quantum_disabled():
    result = classifier_service.classify(transcript="hi", use_quantum=True)
    # QUANTUM_ENABLED is False in the test env, so no quantum data.
    assert result["ok"] is True
    assert result["data"].get("quantum") is None
