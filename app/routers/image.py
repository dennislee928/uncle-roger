"""Image router: generate + refine image endpoints.

Workflow topology:
  NLP Processing -> Image Generation (HTTP to TinyTrope/Stable Diffusion)
  -> satisfaction gate (loop back to Image Generation if not satisfied).
"""

from __future__ import annotations

import logging

from fastapi import APIRouter, Form

from app.core.config import settings
from app.services import image_gen as image_service
from app.services.storage import store_image

logger = logging.getLogger("uncle_roger.router.image")

router = APIRouter(prefix="", tags=["image"])


@router.post("/image/generate")
def image_generate(session_id: str = Form(...), prompt: str = Form(...)):
    """Generate an image from a text prompt."""
    # Consent gate 1 (voice input already granted) gates image generation too.
    if not settings.PATIENT_CONSENT_1:
        return {
            "ok": False,
            "data": None,
            "error": "consent not given: PATIENT_CONSENT_1 is false",
        }

    result = image_service.generate_image(prompt)
    if not result.get("ok"):
        return result

    data = result["data"]
    try:
        store_image(session_id, data["prompt"], data["image_url"], satisfied=False)
    except Exception as exc:
        logger.warning("failed to store image: %s", exc)

    return {
        "ok": True,
        "data": {
            "session_id": session_id,
            "image_url": data["image_url"],
            "prompt": data["prompt"],
            "demo": data.get("demo", False),
            "note": result.get("note"),
            "satisfied": False,
        },
        "error": None,
    }


@router.post("/image/refine")
def image_refine(
    session_id: str = Form(...),
    prompt: str = Form(...),
    feedback: str = Form(...),
    satisfied: bool = Form(False),
):
    """Refine an image based on patient voice feedback.

    If ``satisfied`` is true the satisfaction gate passes and the workflow
    proceeds to Data Analysis. Otherwise the prompt is adjusted, a new image is
    generated (loop back to Image Generation), and ``satisfied`` is false.
    """
    if not settings.PATIENT_CONSENT_1:
        return {
            "ok": False,
            "data": None,
            "error": "consent not given: PATIENT_CONSENT_1 is false",
        }

    result = image_service.refine_image(prompt, feedback, satisfied=satisfied)
    if not result.get("ok"):
        return result

    data = result["data"]
    if not data.get("satisfied") and data.get("image_url"):
        try:
            store_image(session_id, data["prompt"], data["image_url"], satisfied=False)
        except Exception as exc:
            logger.warning("failed to store refined image: %s", exc)

    return {
        "ok": True,
        "data": {
            "session_id": session_id,
            "satisfied": data.get("satisfied", False),
            "image_url": data.get("image_url"),
            "prompt": data.get("prompt"),
            "demo": data.get("demo", False),
        },
        "error": None,
    }

