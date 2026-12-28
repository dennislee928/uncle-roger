"""Tests for the Wav2Vec2 STT service (demo/degraded path offline)."""

from app.services import stt as stt_service


def test_transcribe_demo_when_model_unavailable(wav_bytes, monkeypatch):
    # Force the degraded path: no model loaded, no network download.
    monkeypatch.setattr(stt_service, "_processor", None)
    monkeypatch.setattr(stt_service, "_model", None)
    monkeypatch.setattr(stt_service, "_model_error", "model not downloaded")

    result = stt_service.transcribe(wav_bytes)

    assert result["ok"] is True
    assert "transcript" in result["data"]
    assert result["data"]["transcript"]
    assert result["demo"] is True
    assert "note" in result


def test_transcribe_envelope_shape(wav_bytes, monkeypatch):
    monkeypatch.setattr(stt_service, "_processor", None)
    monkeypatch.setattr(stt_service, "_model", None)
    monkeypatch.setattr(stt_service, "_model_error", "x")

    result = stt_service.transcribe(wav_bytes)
    assert set(result.keys()) == {"ok", "data", "error", "demo", "note"}
    assert result["error"] is None
