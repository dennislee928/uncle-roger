"""Data Analysis & Classification module: multimodal XGBoost / SVM.

Combines transcript (text) and image features into a feature vector and classifies
the patient assessment. XGBoost is the primary model; a rule-based classifier is
the fallback. When ``QUANTUM_ENABLED`` is true, an optional Qiskit QSVM/QNN path
is offered (gracefully degraded if Qiskit is unavailable).

Because no real patient dataset ships with this project, the classical models are
trained on deterministic synthetic data so behaviour is reproducible and the
service is runnable out of the box. Results are clearly marked as demo output.
"""

from __future__ import annotations

import json
import logging
from typing import Optional

from app.core.config import settings

logger = logging.getLogger("uncle_roger.classifier")

# Deterministic synthetic training data so the demo runs offline.
_N_SAMPLES = 400
_N_FEATURES = 8

# Simple lexicon for keyword-based rule fallback.
_NEGATIVE_WORDS = {
    "sad", "depressed", "depression", "anxious", "anxiety", "hopeless",
    "suicidal", "panic", "fearful", "lonely", "empty", "worthless",
    "tired", "exhausted", "insomnia", "sleeping", "cry", "crying",
}
_POSITIVE_WORDS = {
    "happy", "joy", "hopeful", "calm", "relaxed", "confident",
    "energetic", "good", "better", "peaceful", "content",
}

_model = None
_model_error: Optional[str] = None


def _sigmoid(x: float) -> float:
    import math
    return 1.0 / (1.0 + math.exp(-x))


def _train_dummy_model():
    """Train a small, deterministic XGBoost classifier on synthetic data."""
    import numpy as np
    import xgboost as xgb

    rng = np.random.RandomState(42)
    X = rng.randn(_N_SAMPLES, _N_FEATURES)
    # Label = high risk when negative-signal features dominate.
    linear = (
        1.2 * X[:, 0]
        - 0.9 * X[:, 1]
        + 1.0 * X[:, 2]
        + 0.6 * X[:, 3]
        - 0.7 * X[:, 4]
        + 0.4 * X[:, 5]
    )
    probs = 1.0 / (1.0 + np.exp(-linear))
    y = (probs > 0.5).astype(int)

    model = xgb.XGBClassifier(
        n_estimators=30, max_depth=3, learning_rate=0.1,
        subsample=0.8, random_state=42, eval_metric="logloss",
    )
    model.fit(X, y)
    logger.info("Dummy XGBoost classifier trained on synthetic data")
    return model


def _get_model():
    global _model, _model_error
    if _model_error is not None:
        return None
    if _model is not None:
        return _model
    try:
        _model = _train_dummy_model()
    except Exception as exc:  # graceful degradation
        _model_error = str(exc)
        logger.warning("XGBoost unavailable (%s); using rule-based fallback", exc)
    return _model


def _extract_features(transcript: str, image_prompt: str = "", iterations: int = 0) -> list:
    """Build an 8-dimensional multimodal feature vector from text + image."""
    import math

    text = (transcript or "").lower()
    words = text.split()
    n_words = max(len(words), 1)
    neg_hits = sum(1 for w in words if w.strip(".,!?:;\"'") in _NEGATIVE_WORDS)
    pos_hits = sum(1 for w in words if w.strip(".,!?:;\"'") in _POSITIVE_WORDS)

    prompt_lower = (image_prompt or "").lower()
    brightness = 1.0 if ("bright" in prompt_lower or "vivid" in prompt_lower) else 0.0
    darkness = 1.0 if ("dark" in prompt_lower and "bright" not in prompt_lower) else 0.0

    features = [
        min(n_words / 50.0, 1.0),            # 0: transcript length
        min(len(words) / 20.0, 1.0),        # 1: keyword-ish density proxy
        min(neg_hits / 5.0, 1.0),           # 2: negative signal
        min(pos_hits / 5.0, 1.0),           # 3: positive signal
        brightness,                          # 4: image brightness modifier
        darkness,                            # 5: image darkness modifier
        min(iterations / 5.0, 1.0),          # 6: refinement iterations
        0.5,                                 # 7: reserved (patient baseline)
    ]
    return features


def _rule_based(transcript: str, image_prompt: str = "", iterations: int = 0) -> dict:
    """Pure-Python heuristic classification (last-resort fallback)."""
    features = _extract_features(transcript, image_prompt, iterations)
    score = (
        1.2 * features[0]
        - 0.9 * features[1]
        + 1.0 * features[2]
        + 0.6 * features[3]
        + 0.4 * features[5]
        - 0.4 * features[4]
    )
    prob = _sigmoid(score)
    if prob >= 0.66:
        level, label = "high", "significant symptoms indicated"
    elif prob >= 0.33:
        level, label = "moderate", "moderate symptoms indicated"
    else:
        level, label = "low", "mild or no significant symptoms indicated"
    return {
        "level": level,
        "label": label,
        "probability": round(prob, 4),
        "model": "rule",
        "demo": True,
        "features": features,
    }


def classify(transcript: str, image_prompt: str = "", iterations: int = 0,
             use_quantum: bool = False) -> dict:
    """Classify combined voice + image data.

    Returns an envelope: {"ok": bool, "data": {assessment, model_used, demo},
    "error": str|None}.
    """
    result = None
    model_used = settings.CLASSIFIER_MODEL

    if model_used == "xgboost":
        model = _get_model()
        if model is not None:
            try:
                import numpy as np

                features = _extract_features(transcript, image_prompt, iterations)
                prob = float(model.predict_proba([features])[0][1])
                if prob >= 0.66:
                    level, label = "high", "significant symptoms indicated"
                elif prob >= 0.33:
                    level, label = "moderate", "moderate symptoms indicated"
                else:
                    level, label = "low", "mild or no significant symptoms indicated"
                result = {
                    "level": level,
                    "label": label,
                    "probability": round(prob, 4),
                    "model": "xgboost",
                    "demo": True,
                    "features": features,
                }
            except Exception as exc:  # fall through to fallback
                logger.warning("XGBoost prediction failed (%s); falling back", exc)
                model_used = settings.CLASSIFIER_FALLBACK or "rule"
        else:
            model_used = settings.CLASSIFIER_FALLBACK or "rule"

    if result is None:
        result = _rule_based(transcript, image_prompt, iterations)
        model_used = result.get("model", "rule")

    # Optional quantum path (Qiskit QSVM/QNN).
    if use_quantum and settings.QUANTUM_ENABLED:
        try:
            from app.services.quantum import quantum_classify
            qr = quantum_classify(features if result else None,
                                  transcript=transcript)
            if qr.get("ok"):
                result["quantum"] = qr["data"]
                model_used = "qsvm"
        except Exception as exc:  # graceful degradation
            logger.warning("Quantum classification unavailable (%s)", exc)
            result["quantum"] = {"ok": False, "error": str(exc)}

    return {
        "ok": True,
        "data": {
            "assessment": result,
            "model_used": model_used,
        },
        "error": None,
    }

