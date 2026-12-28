"""Optional quantum module: IBM Qiskit QSVM / QNN behind a feature flag.

Provides quantum-assisted classification (QSVM/QNN) when QUANTUM_ENABLED=true.
The n8n workflow sends data to a quantum lab, waits 5 hours, retrieves and
cleans the result; here the wait is simulated with QUANTUM_WAIT_SECONDS.

Graceful degradation: if Qiskit is missing, the flag is off, or computation
fails, a clear error is returned and the caller falls back to classical models.
"""

from __future__ import annotations

import logging
import time
from typing import Optional

from app.core.config import settings

logger = logging.getLogger("uncle_roger.quantum")


def _simulate_wait():
    """Simulate the n8n 'Wait 5 hours' quantum-lab round trip."""
    wait = max(0, min(settings.QUANTUM_WAIT_SECONDS, 30))
    logger.info("Simulating quantum-lab wait of %s second(s)", wait)
    time.sleep(wait)


def quantum_classify(features: Optional[list] = None, transcript: str = "") -> dict:
    """Run a Qiskit QSVM/QNN classification.

    Returns {"ok": bool, "data": {...}, "error": str|None}.
    """
    if not settings.QUANTUM_ENABLED:
        return {
            "ok": False,
            "data": None,
            "error": "quantum features disabled (QUANTUM_ENABLED=false)",
        }

    try:
        from qiskit import QuantumCircuit  # noqa: F401  (availability check)
        from qiskit.quantum_info import Statevector  # noqa: F401
    except Exception as exc:
        return {
            "ok": False,
            "data": None,
            "error": f"Qiskit unavailable: {exc}",
        }

    try:
        _simulate_wait()
        # Deterministic demo quantum result: encode transcript length into a
        # single qubit and measure probabilities (stand-in for QSVM/QNN).
        from qiskit import QuantumCircuit
        from qiskit.quantum_info import Statevector

        value = min(len(transcript or "") % 8, 7)
        qc = QuantumCircuit(3)
        for i in range(3):
            if (value >> i) & 1:
                qc.x(i)
        qc.h(0)
        qc.cx(0, 1)
        qc.cx(0, 2)
        state = Statevector(qc)
        probs = state.probabilities()
        predicted = int(probs.argmax())
        confidence = float(probs[predicted])

        result = {
            "backend": settings.QUANTUM_BACKEND,
            "predicted_class": predicted,
            "confidence": round(confidence, 4),
            "probabilities": [round(float(p), 4) for p in probs],
            "demo": True,
            "note": "demo Qiskit circuit; not a trained clinical model",
        }
        return {"ok": True, "data": result, "error": None}
    except Exception as exc:  # graceful degradation
        logger.exception("Quantum classification failed")
        return {
            "ok": False,
            "data": None,
            "error": f"quantum computation failed: {exc}",
        }


def store_if_enabled(session_id: str, result: dict, db_session=None) -> Optional[dict]:
    """Persist a quantum result if the feature is enabled."""
    if not settings.QUANTUM_ENABLED:
        return None
    from app.services.storage import store_quantum_result
    return store_quantum_result(session_id, result, db=db_session)

