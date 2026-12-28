"""Summary router: summary generation + encrypted storage endpoint.

Workflow topology:
  Classification Results -> Personalized Summary (OpenAI GPT)
  -> encrypted storage (SQLite default / PostgreSQL).

Consent gate 3 ("If patient agreed2") branches before storage.
"""

from __future__ import annotations

import logging

from fastapi import APIRouter, Form

from app.core.config import settings
from app.services import summarizer as summarizer_service
from app.services.storage import store_summary

logger = logging.getLogger("uncle_roger.router.summary")

router = APIRouter(prefix="", tags=["summary"])


@router.post("/summary")
def summary(
    session_id: str = Form(...),
    assessment: str = Form(...),
    transcript: str = Form(""),
    keywords: str = Form(""),
):
    """Generate a personalized summary from the assessment and store it.

    ``assessment`` may be a JSON string or a plain-text summary of the
    classification result. ``keywords`` is a JSON string list (optional).
    """
    # Consent gate 3: "If patient agreed2" before summary storage.
    if not settings.PATIENT_CONSENT_3:
        return {
            "ok": False,
            "data": None,
            "error": "consent not given: PATIENT_CONSENT_3 is false",
        }

    import json

    try:
        assessment_obj = json.loads(assessment)
    except Exception:
        assessment_obj = {"text": assessment}

    try:
        keywords_list = json.loads(keywords) if keywords else []
    except Exception:
        keywords_list = []

    result = summarizer_service.generate_summary(
        assessment=assessment_obj,
        transcript=transcript,
        keywords=keywords_list,
    )
    if not result.get("ok"):
        return result

    data = result["data"]
    summary_text = data["summary"]

    try:
        store_summary(session_id, summary_text, consent_3=settings.PATIENT_CONSENT_3)
    except Exception as exc:
        logger.warning("failed to store summary: %s", exc)

    return {
        "ok": True,
        "data": {
            "session_id": session_id,
            "summary": summary_text,
            "demo": data.get("demo", False),
            "note": result.get("note"),
        },
        "error": None,
    }

