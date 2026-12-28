"""Tests for the encrypted storage service (SQLite)."""

from sqlalchemy import text

from app.services import storage as storage_service
from app.db import session as db_session
from app.db import models


def _fresh_session():
    db_session._engine = None
    db_session._SessionLocal = None
    db_session.init_db()
    return db_session.get_session_local()()


def test_store_and_get_transcript_roundtrip():
    db = _fresh_session()
    try:
        storage_service.store_transcript(
            session_id="s1",
            transcript="I feel anxious.",
            keywords=[{"text": "anxious", "label": "ADJ"}],
            consent_1=True,
            db=db,
        )
        record = storage_service.get_transcript("s1", db=db)
        assert record is not None
        assert record["transcript"] == "I feel anxious."
        assert record["keywords"] == [{"text": "anxious", "label": "ADJ"}]
        assert record["session_id"] == "s1"
    finally:
        db.close()


def test_get_transcript_missing_session():
    db = _fresh_session()
    try:
        assert storage_service.get_transcript("nope", db=db) is None
    finally:
        db.close()


def test_store_summary_roundtrip():
    db = _fresh_session()
    try:
        storage_service.store_summary("s1", "Patient is doing well.", consent_3=True, db=db)
        summaries = storage_service.list_summaries(db=db)
        found = [s for s in summaries if s["session_id"] == "s1"]
        assert found
        assert found[0]["summary"] == "Patient is doing well."
    finally:
        db.close()


def test_stored_transcript_is_encrypted_in_db():
    db = _fresh_session()
    try:
        storage_service.store_transcript(
            session_id="s2", transcript="secret text",
            keywords=[], consent_1=True, db=db,
        )
    finally:
        db.close()
    eng = db_session.get_engine()
    with eng.connect() as conn:
        row = conn.execute(
            text("SELECT transcript FROM transcripts WHERE session_id='s2'")
        ).fetchone()
    assert row is not None
    assert row[0] != "secret text"
    assert "secret" not in row[0]


def test_consent_record_created():
    db = _fresh_session()
    try:
        storage_service.store_transcript(
            session_id="s3", transcript="t", keywords=[], consent_1=True, db=db,
        )
        consents = db.query(models.PatientConsent).all()
        assert any(c.consent_type == "consent_1" and c.granted for c in consents)
    finally:
        db.close()
