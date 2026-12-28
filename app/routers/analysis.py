"""Analysis router: multimodal classification endpoint.

Workflow topology:
  Combined Data: Voice + Image -> Classification (XGBoost primary / SVM fallback)
  -> optional Quantum lab (Qiskit QSVM/QNN when QUANTUM_ENABLED).
"""

from __future__ import annotations

import logging

from fastapi import APIRouter, Form

from app.core.config import settings
from app.services import classifier as classifier_service
from app.services.storage import store_assessment

logger = logging.getLogger("uncle_roger.router.analysis")

router = APIRouter(prefix="", tags=["analysis"])


@router.post("/analysis")
def analysis(
    session_id: str = Form(...),
    transcript: str = Form(...),
    image_prompt: str = Form(""),
    iterations: int = Form(0),
    use_quantum: bool = Form(False),
):
    """Classify combined voice + image data.

    XGBoost is the primary model; a rule-based classifier is the fallback.
    Quantum classification is used only when QUANTUM_ENABLED=true and
    ``use_quantum`` is requested.
    """
    # Consent gate 2: "If patient agreed" before data analysis.
    if not settings.PATIENT_CONSENT_2:
        return {
            "ok": False,
            "data": None,
            "error": "consent not given: PATIENT_CONSENT_2 is false",
        }

    result = classifier_service.classify(
        transcript=transcript,
        image_prompt=image_prompt,
        iterations=iterations,
        use_quantum=use_quantum and settings.QUANTUM_ENABLED,
    )
    if not result.get("ok"):
        return result

    data = result["data"]
    assessment = data["assessment"]

    try:
        store_assessment(session_id, assessment, data.get("model_used", "unknown"),
                         consent_2=settings.PATIENT_CONSENT_2)
    except Exception as exc:
        logger.warning("failed to store assessment: %s", exc)

    return {
        "ok": True,
        "data": {
            "session_id": session_id,
            "assessment": assessment,
            "model_used": data.get("model_used"),
            "demo": assessment.get("demo", False),
            "quantum": data.get("quantum"),
        },
        "error": None,
    }

