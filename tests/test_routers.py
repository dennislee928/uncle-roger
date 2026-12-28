"""Tests for the FastAPI routers (endpoints + consent gates)."""

import pytest

from app.core.config import settings


@pytest.fixture
def fake_stt_nlp(monkeypatch):
    import app.routers.audio as audio_router

    monkeypatch.setattr(
        audio_router.stt_service,
        "transcribe",
        lambda audio_bytes: {
            "ok": True,
            "data": {
                "transcript": "I feel anxious and cannot sleep well at night.",
            },
            "error": None,
            "demo": True,
            "note": "fake",
        },
    )
    monkeypatch.setattr(
        audio_router.nlp_service,
        "extract_keywords",
        lambda text: [
            {"text": "anxious", "label": "ADJ"},
            {"text": "sleep", "label": "NOUN"},
        ],
    )


def test_health(client):
    response = client.get("/health")
    assert response.status_code == 200
    assert response.json()["ok"] is True


def test_root(client):
    response = client.get("/")
    assert response.status_code == 200
    assert "endpoints" in response.json()["data"]


def test_audio_input_without_consent(client, monkeypatch, wav_b64):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_1", False)
    response = client.post("/audio-input", data={
        "session_id": "s-consent",
        "audio_base64": wav_b64,
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is False
    assert "consent" in body["error"].lower()


def test_audio_input_success(client, wav_b64, monkeypatch, fake_stt_nlp):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_1", True)
    response = client.post("/audio-input", data={
        "session_id": "s1",
        "audio_base64": wav_b64,
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is True
    assert body["data"]["transcript"] == "I feel anxious and cannot sleep well at night."
    assert body["data"]["keywords"] == [
        {"text": "anxious", "label": "ADJ"},
        {"text": "sleep", "label": "NOUN"},
    ]
    assert body["data"]["session_id"] == "s1"


def test_image_generate(client, monkeypatch):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_1", True)
    response = client.post("/image/generate", data={
        "session_id": "s-img",
        "prompt": "a calm blue sky",
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is True
    assert body["data"]["image_url"]
    assert body["data"]["prompt"] == "a calm blue sky"
    assert body["data"]["satisfied"] is False


def test_image_refine_satisfied(client, monkeypatch):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_1", True)
    response = client.post("/image/refine", data={
        "session_id": "s-img",
        "prompt": "a calm blue sky",
        "feedback": "it is perfect",
        "satisfied": "true",
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is True
    assert body["data"]["satisfied"] is True


def test_image_refine_not_satisfied(client, monkeypatch):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_1", True)
    response = client.post("/image/refine", data={
        "session_id": "s-img",
        "prompt": "a calm blue sky",
        "feedback": "make it brighter",
        "satisfied": "false",
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is True
    assert body["data"]["satisfied"] is False
    assert body["data"]["image_url"].startswith("demo://")


def test_analysis_without_consent(client, monkeypatch):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_2", False)
    response = client.post("/analysis", data={
        "session_id": "s-an",
        "transcript": "I feel sad",
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is False
    assert "consent" in body["error"].lower()


def test_analysis_success(client, monkeypatch):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_2", True)
    response = client.post("/analysis", data={
        "session_id": "s-an",
        "transcript": "I feel very sad and hopeless",
        "image_prompt": "dark moody",
        "iterations": "1",
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is True
    assert body["data"]["assessment"]["level"] in ("low", "moderate", "high")
    assert body["data"]["model_used"] in ("xgboost", "rule")


def test_summary_without_consent(client, monkeypatch):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_3", False)
    response = client.post("/summary", data={
        "session_id": "s-sum",
        "assessment": '{"level": "moderate"}',
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is False
    assert "consent" in body["error"].lower()


def test_summary_success(client, monkeypatch):
    monkeypatch.setattr(settings, "PATIENT_CONSENT_3", True)
    response = client.post("/summary", data={
        "session_id": "s-sum",
        "transcript": "I feel anxious.",
        "keywords": '[{"text": "anxious", "label": "ADJ"}]',
        "assessment": '{"level": "moderate", "label": "moderate symptoms indicated"}',
    })
    assert response.status_code == 200
    body = response.json()
    assert body["ok"] is True
    assert body["data"]["summary"]
    assert body["data"]["session_id"] == "s-sum"


def test_full_workflow_call_graph(
    client, monkeypatch, fake_stt_nlp, wav_b64,
):
    """Exercise the n8n topology as a Python call graph end-to-end."""
    monkeypatch.setattr(settings, "PATIENT_CONSENT_1", True)
    monkeypatch.setattr(settings, "PATIENT_CONSENT_2", True)
    monkeypatch.setattr(settings, "PATIENT_CONSENT_3", True)

    # 1. Voice input -> STT -> NLP
    r1 = client.post("/audio-input", data={"session_id": "wf", "audio_base64": wav_b64})
    assert r1.json()["ok"] is True
    transcript = r1.json()["data"]["transcript"]
    assert transcript  # non-empty thanks to fake STT

    # 2. Image generation
    r2 = client.post("/image/generate", data={
        "session_id": "wf", "prompt": transcript,
    })
    assert r2.json()["ok"] is True

    # 3. Refinement loop until satisfied
    r3 = client.post("/image/refine", data={
        "session_id": "wf", "prompt": transcript,
        "feedback": "make it brighter", "satisfied": "false",
    })
    assert r3.json()["ok"] is True
    assert r3.json()["data"]["satisfied"] is False
    r4 = client.post("/image/refine", data={
        "session_id": "wf", "prompt": transcript,
        "feedback": "it is perfect", "satisfied": "true",
    })
    assert r4.json()["data"]["satisfied"] is True

    # 4. Multimodal classification
    r5 = client.post("/analysis", data={
        "session_id": "wf", "transcript": transcript,
        "image_prompt": transcript, "iterations": "1",
    })
    assert r5.json()["ok"] is True
    assessment = r5.json()["data"]["assessment"]

    # 5. Personalized summary + encrypted storage
    r6 = client.post("/summary", data={
        "session_id": "wf",
        "transcript": transcript,
        "keywords": "[]",
        "assessment": '{"level": "' + assessment["level"] + '"}',
    })
    assert r6.json()["ok"] is True
    assert r6.json()["data"]["summary"]
