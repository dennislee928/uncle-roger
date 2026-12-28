"""Summary generation module: GPT-based personalized summary.

Calls the OpenAI API to generate a personalized summary from the assessment.
If the OpenAI API is unavailable or unconfigured, a template-based summary is
returned instead (graceful degradation).
"""

from __future__ import annotations

import json
import logging
from typing import Optional

from app.core.config import settings

logger = logging.getLogger("uncle_roger.summarizer")

_client = None
_client_error: Optional[str] = None


def _get_client():
    global _client, _client_error
    if _client_error is not None:
        return None
    if _client is not None:
        return _client
    try:
        from openai import OpenAI

        if settings.OPENAI_API_KEY and "placeholder" not in settings.OPENAI_API_KEY:
            _client = OpenAI(api_key=settings.OPENAI_API_KEY)
        else:
            _client_error = "no real OpenAI API key configured"
            logger.warning("OpenAI API key not configured; using template summary")
    except Exception as exc:  # graceful degradation
        _client_error = str(exc)
        logger.warning("OpenAI client unavailable (%s); using template summary", exc)
    return _client


def _template_summary(assessment: dict, transcript: str, keywords: list) -> str:
    level = assessment.get("level", "moderate") if isinstance(assessment, dict) else "moderate"
    label = assessment.get("label", "assessment completed") if isinstance(assessment, dict) else "assessment completed"
    kw = ", ".join(k.get("text", "") for k in (keywords or [])[:5]) or "none extracted"
    return (
        f"Personalized Summary (demo mode). The patient's voice input described "
        f"their condition, with key descriptors including: {kw}. "
        f"Multimodal classification ({level} risk) indicates {label}. "
        f"Recommended next steps: discuss these findings with a mental-health "
        f"professional, consider a formal depression/anxiety screening, and "
        f"schedule a follow-up appointment. Generated without an OpenAI API key "
        f"- replace with a GPT-generated summary in production."
    )


def generate_summary(assessment: dict, transcript: str = "", keywords: list = None) -> dict:
    """Generate a personalized summary from the assessment.

    Returns an envelope: {"ok": bool, "data": {"summary": str, "demo": bool},
    "error": str|None}.
    """
    client = _get_client()
    if client is not None:
        try:
            prompt = (
                "You are a clinical documentation assistant. Write a concise, "
                "empathetic personalized summary for a psychiatric outpatient "
                "based on the following assessment. Do not give a definitive "
                "diagnosis; frame findings as observations and recommend "
                "professional follow-up.\n\n"
                f"Transcript: {transcript}\n"
                f"Keywords: {keywords}\n"
                f"Assessment: {json.dumps(assessment)}\n"
            )
            response = client.chat.completions.create(
                model=settings.OPENAI_MODEL,
                messages=[{"role": "user", "content": prompt}],
                temperature=0.4,
            )
            summary = response.choices[0].message.content
            return {
                "ok": True,
                "data": {"summary": summary, "demo": False},
                "error": None,
            }
        except Exception as exc:  # graceful degradation
            logger.warning("OpenAI summary failed (%s); using template", exc)

    summary = _template_summary(assessment, transcript, keywords or [])
    return {
        "ok": True,
        "data": {"summary": summary, "demo": True},
        "error": None,
        "note": f"OpenAI unavailable: {_client_error}",
    }

