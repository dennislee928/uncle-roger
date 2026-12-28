"""Tests for the optional quantum service."""

from app.services import quantum as quantum_service
from app.core.config import settings


def test_quantum_disabled_returns_error():
    result = quantum_service.quantum_classify(transcript="hello")
    assert result["ok"] is False
    assert "disabled" in result["error"]


def test_quantum_enabled_returns_demo_result(monkeypatch):
    monkeypatch.setattr(settings, "QUANTUM_ENABLED", True)
    result = quantum_service.quantum_classify(transcript="hello world")
    assert result["ok"] is True
    data = result["data"]
    assert "predicted_class" in data
    assert "confidence" in data
    assert data["demo"] is True


def test_store_if_enabled_noop_when_disabled():
    assert quantum_service.store_if_enabled("s1", {}) is None
