"""Pytest configuration: isolated test DB and deterministic settings."""

import pytest

from app.core.config import settings
from app.db import session as db_session


@pytest.fixture(autouse=True)
def _test_env(monkeypatch, tmp_path):
    """Isolate each test: temp SQLite DB, consent gates on, no external services."""
    db_file = tmp_path / "test.db"
    monkeypatch.setattr(settings, "DATABASE_URL", f"sqlite:///{db_file}")
    monkeypatch.setattr(settings, "PATIENT_CONSENT_1", True)
    monkeypatch.setattr(settings, "PATIENT_CONSENT_2", True)
    monkeypatch.setattr(settings, "PATIENT_CONSENT_3", True)
    monkeypatch.setattr(settings, "QUANTUM_ENABLED", False)
    monkeypatch.setattr(settings, "INSIGHT_BOT_ENABLED", False)
    monkeypatch.setattr(settings, "LOG_LEVEL", "WARNING")
    # Reset the cached SQLAlchemy engine so it picks up the temp DATABASE_URL.
    db_session._engine = None
    db_session._SessionLocal = None
    db_session.init_db()
    yield


@pytest.fixture
def client():
    from fastapi.testclient import TestClient
    from app.main import app
    return TestClient(app)


@pytest.fixture
def wav_bytes():
    """A minimal valid 16-bit mono WAV buffer (1 second of silence, 16 kHz)."""
    import struct

    sample_rate = 16000
    n_samples = sample_rate  # 1 second
    n_channels = 1
    sample_width = 2
    byte_rate = sample_rate * n_channels * sample_width
    block_align = n_channels * sample_width
    data = b"\x00\x00" * n_samples
    header = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF", 36 + len(data), b"WAVE", b"fmt ", 16, 1, n_channels,
        sample_rate, byte_rate, block_align, sample_width * 8,
        b"data", len(data),
    )
    return header + data


@pytest.fixture
def wav_b64(wav_bytes):
    import base64

    return base64.b64encode(wav_bytes).decode("ascii")
