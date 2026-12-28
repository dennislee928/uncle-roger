"""Audio router: POST /audio-input webhook.

Entry point of the n8n workflow topology:
  Webhook Trigger -> Speech Recognition (Wav2Vec2) -> NLP Processing (spaCy)

Consent gate 1 ("If patient agreed") branches before STT: if
PATIENT_CONSENT_1 is false the request is rejected.
"""

from __future__ import annotations

import base64
import logging
import uuid

from fastapi import APIRouter, File, Form, UploadFile, HTTPException

from app.core.config import settings
from app.services import stt as stt_service, nlp as nlp_service
from app.services.storage import store_transcript

logger = logging.getLogger("uncle_roger.router.audio")

router = APIRouter(prefix="", tags=["audio"])


@router.post("/audio-input")
async def audio_input(
    session_id: str = Form(None),
    audio: UploadFile = File(None),
    audio_base64: str = Form(None),
    patient_consent: bool = Form(False),
):
    """Transcribe uploaded WAV audio and extract keywords.

    Accepts multipart/form-data with either an ``audio`` file (WAV) or an
    ``audio_base64`` field. Returns ``{"transcript", "keywords"}``.
    """
    # Consent gate 1: "If patient agreed" before Speech Recognition.
    if not settings.PATIENT_CONSENT_1 and not patient_consent:
        return {
            "ok": False,
            "data": None,
            "error": "consent not given: PATIENT_CONSENT_1 is false",
        }

    sid = session_id or str(uuid.uuid4())

    if audio is not None:
        audio_bytes = await audio.read()
    elif audio_base64:
        try:
            audio_bytes = base64.b64decode(audio_base64)
        except Exception as exc:
            return {"ok": False, "data": None, "error": f"invalid audio_base64: {exc}"}
    else:
        return {"ok": False, "data": None, "error": "no audio provided"}

    if not audio_bytes:
        return {"ok": False, "data": None, "error": "empty audio payload"}

    # Speech Recognition (Wav2Vec2)
    stt_result = stt_service.transcribe(audio_bytes)
    if not stt_result.get("ok"):
        return stt_result

    transcript = stt_result["data"]["transcript"]

    # NLP Processing (spaCy)
    keywords = nlp_service.extract_keywords(transcript)

    # Store transcript + keywords (encrypted) when consent given.
    try:
        store_transcript(sid, transcript, keywords, consent_1=settings.PATIENT_CONSENT_1)
    except Exception as exc:
        logger.warning("failed to store transcript: %s", exc)

    logger.info("audio-input processed session=%s transcript_demo=%s",
                sid, stt_result["data"].get("demo", False))

    return {
        "ok": True,
        "data": {
            "session_id": sid,
            "transcript": transcript,
            "keywords": keywords,
            "stt_demo": stt_result["data"].get("demo", False),
            "stt_note": stt_result.get("note"),
        },
        "error": None,
    }

