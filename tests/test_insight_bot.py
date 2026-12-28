"""Tests for the optional Insight Bot service."""

from app.services import insight_bot as insight_service
from app.core.config import settings


def test_insight_bot_disabled_returns_error():
    result = insight_service.run_insight_bot("I feel sad")
    assert result["ok"] is False
    assert "disabled" in result["error"]


def test_insight_bot_enabled_demo_when_no_llm(monkeypatch):
    monkeypatch.setattr(settings, "INSIGHT_BOT_ENABLED", True)
    result = insight_service.run_insight_bot("I feel anxious today")
    assert result["ok"] is True
    assert result["data"]["response"]
    assert result["data"]["demo"] is True


def test_insight_bot_envelope_shape(monkeypatch):
    monkeypatch.setattr(settings, "INSIGHT_BOT_ENABLED", True)
    result = insight_service.run_insight_bot("hello")
    assert set(result.keys()) == {"ok", "data", "error", "note"}
