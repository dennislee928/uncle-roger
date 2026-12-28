"""Voice Input module: Wav2Vec2 speech-to-text.

Transcribes WAV audio (16 kHz mono expected) using
``facebook/wav2vec2-large-960h`` from Hugging Face Transformers.

If torch/transformers are unavailable or the model cannot be loaded, the
service falls back to a clearly-marked demo transcription rather than
crashing (graceful degradation).
"""

from __future__ import annotations

import io
import logging
import wave
from typing import Optional

import numpy as np

from app.core.config import settings

logger = logging.getLogger("uncle_roger.stt")

_processor = None
_model = None
_model_error: Optional[str] = None


def _load_model():
    """Lazy-load the Wav2Vec2 processor and model."""
    global _processor, _model, _model_error
    if _model_error is not None:
        return
    if _processor is not None and _model is not None:
        return
    try:
        import torch  # noqa: F401
        from transformers import Wav2Vec2ForCTC, Wav2Vec2Processor

        _processor = Wav2Vec2Processor.from_pretrained(settings.STT_MODEL)
        _model = Wav2Vec2ForCTC.from_pretrained(settings.STT_MODEL)
        _model.to(settings.STT_DEVICE)
        _model.eval()
        logger.info("Wav2Vec2 model loaded: %s", settings.STT_MODEL)
    except Exception as exc:  # graceful degradation
        _model_error = str(exc)
        logger.warning("Wav2Vec2 unavailable (%s); using demo transcription", exc)


def _read_wav(audio_bytes: bytes):
    """Read a WAV byte buffer into a float32 mono numpy array at 16 kHz."""
    with wave.open(io.BytesIO(audio_bytes), "rb") as wf:
        n_channels = wf.getnchannels()
        sample_width = wf.getsampwidth()
        frame_rate = wf.getframerate()
        n_frames = wf.getnframes()
        raw = wf.readframes(n_frames)

    if sample_width == 2:
        dtype = np.int16
    elif sample_width == 4:
        dtype = np.int32
    elif sample_width == 1:
        dtype = np.uint8
    else:
        dtype = np.int16

    audio = np.frombuffer(raw, dtype=dtype).astype(np.float32)
    if dtype == np.uint8:
        audio = (audio - 128) / 128.0
    else:
        audio /= np.iinfo(dtype).max if np.issubdtype(dtype, np.integer) else 1.0

    if n_channels > 1:
        audio = audio.reshape(-1, n_channels).mean(axis=1)

    if frame_rate != settings.STT_SAMPLING_RATE and len(audio) > 1:
        duration = len(audio) / frame_rate
        new_len = int(duration * settings.STT_SAMPLING_RATE)
        audio = np.interp(
            np.linspace(0, len(audio) - 1, new_len), np.arange(len(audio)), audio
        )
    return audio, settings.STT_SAMPLING_RATE


def transcribe(audio_bytes: bytes) -> dict:
    """Transcribe WAV audio bytes.

    Returns an envelope: {"ok": bool, "data": {"transcript": str},
    "error": str|None, "demo": bool}.
    """
    _load_model()

    if _processor is None or _model is None:
        return {
            "ok": True,
            "data": {
                "transcript": "[DEMO MODE] I am feeling anxious and have trouble sleeping."
            },
            "error": None,
            "demo": True,
            "note": f"Wav2Vec2 unavailable: {_model_error}",
        }

    try:
        import torch

        audio, rate = _read_wav(audio_bytes)
        inputs = _processor(audio, sampling_rate=rate, return_tensors="pt")
        inputs = {k: v.to(settings.STT_DEVICE) for k, v in inputs.items()}

        with torch.no_grad():
            logits = _model(**inputs).logits
        predicted_ids = torch.argmax(logits, dim=-1)
        transcript = _processor.batch_decode(predicted_ids)[0]

        return {
            "ok": True,
            "data": {"transcript": transcript},
            "error": None,
            "demo": False,
        }
    except Exception as exc:  # graceful degradation
        logger.exception("STT transcription failed")
        return {
            "ok": True,
            "data": {
                "transcript": "[DEMO MODE] I am feeling anxious and have trouble sleeping."
            },
            "error": None,
            "demo": True,
            "note": str(exc),
        }
