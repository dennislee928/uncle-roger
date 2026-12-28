"""Encrypted storage module: SQLite (default) or PostgreSQL.

Stores transcripts, keywords, images, assessments, summaries and consent
records. Sensitive fields (transcript, keywords, assessment result, summary)
are AES-256 encrypted before being written.
"""

from __future__ import annotations

import json
import logging
from typing import Any, Dict, List, Optional

from sqlalchemy.orm import Session

from app.core.security import decrypt, encrypt
from app.db.session import get_db, session_scope
from app.db import models

logger = logging.getLogger("uncle_roger.storage")


def _record_consent(db: Session, consent_type: str, granted: bool) -> models.PatientConsent:
    record = models.PatientConsent(consent_type=consent_type, granted=granted)
    db.add(record)
    db.flush()
    return record


def store_transcript(
    session_id: str,
    transcript: str,
    keywords: List[dict],
    consent_1: bool = False,
    db: Optional[Session] = None,
) -> Dict[str, Any]:
    """Store a transcript and its keywords (encrypted)."""
    def _work(session: Session) -> Dict[str, Any]:
        if consent_1:
            _record_consent(session, "consent_1", True)
        record = models.Transcript(
            session_id=session_id,
            transcript=encrypt(transcript),
        )
        session.add(record)
        session.flush()
        for kw in (keywords or []):
            session.add(models.Keyword(
                transcript_id=record.id,
                keyword=encrypt(kw.get("text", "")),
                label=kw.get("label"),
            ))
        session.commit()
        session.refresh(record)
        return {"transcript_id": record.id, "session_id": session_id}

    if db is not None:
        return _work(db)
    with session_scope() as session:
        return _work(session)


def get_transcript(session_id: str, db: Optional[Session] = None) -> Optional[Dict[str, Any]]:
    """Fetch and decrypt the latest transcript + keywords for a session."""
    def _work(session: Session):
        record = (
            session.query(models.Transcript)
            .filter(models.Transcript.session_id == session_id)
            .order_by(models.Transcript.created_at.desc())
            .first()
        )
        if record is None:
            return None
        keywords = []
        for kw in record.keywords:
            keywords.append({"text": decrypt(kw.keyword), "label": kw.label})
        return {
            "transcript_id": record.id,
            "session_id": record.session_id,
            "transcript": decrypt(record.transcript),
            "keywords": keywords,
            "created_at": record.created_at.isoformat() if record.created_at else None,
        }

    if db is not None:
        return _work(db)
    with session_scope() as session:
        return _work(session)


def store_image(
    session_id: str,
    prompt: str,
    image_url: str,
    satisfied: bool,
    db: Optional[Session] = None,
) -> Dict[str, Any]:
    def _work(session: Session):
        record = models.Image(
            session_id=session_id,
            prompt=prompt,
            image_url=image_url,
            satisfied=satisfied,
        )
        session.add(record)
        session.commit()
        session.refresh(record)
        return {
            "image_id": record.id,
            "session_id": record.session_id,
            "prompt": record.prompt,
            "image_url": record.image_url,
            "satisfied": record.satisfied,
        }

    if db is not None:
        return _work(db)
    with session_scope() as session:
        return _work(session)


def store_assessment(
    session_id: str,
    assessment: dict,
    model_used: str,
    consent_2: bool = False,
    db: Optional[Session] = None,
) -> Dict[str, Any]:
    """Store a classification assessment (result encrypted)."""
    def _work(session: Session):
        if consent_2:
            _record_consent(session, "consent_2", True)
        record = models.Assessment(
            session_id=session_id,
            model_used=model_used,
            result=encrypt(json.dumps(assessment, default=str)),
        )
        session.add(record)
        session.commit()
        session.refresh(record)
        return {"assessment_id": record.id, "session_id": session_id, "model_used": model_used}

    if db is not None:
        return _work(db)
    with session_scope() as session:
        return _work(session)


def store_summary(
    session_id: str,
    summary: str,
    consent_3: bool = False,
    db: Optional[Session] = None,
) -> Dict[str, Any]:
    """Store a personalized summary (encrypted)."""
    def _work(session: Session):
        if consent_3:
            _record_consent(session, "consent_3", True)
        record = models.Summary(
            session_id=session_id,
            summary=encrypt(summary),
        )
        session.add(record)
        session.commit()
        session.refresh(record)
        return {"summary_id": record.id, "session_id": session_id}

    if db is not None:
        return _work(db)
    with session_scope() as session:
        return _work(session)


def store_quantum_result(session_id: str, result: dict, db: Optional[Session] = None) -> Dict[str, Any]:
    def _work(session: Session):
        record = models.QuantumResult(
            session_id=session_id,
            result=encrypt(json.dumps(result, default=str)),
        )
        session.add(record)
        session.commit()
        session.refresh(record)
        return {"quantum_result_id": record.id, "session_id": session_id}

    if db is not None:
        return _work(db)
    with session_scope() as session:
        return _work(session)


def list_summaries(db: Optional[Session] = None) -> List[Dict[str, Any]]:
    def _work(session: Session):
        rows = session.query(models.Summary).order_by(models.Summary.created_at.desc()).all()
        return [
            {
                "summary_id": r.id,
                "session_id": r.session_id,
                "summary": decrypt(r.summary),
                "created_at": r.created_at.isoformat() if r.created_at else None,
            }
            for r in rows
        ]

    if db is not None:
        return _work(db)
    with session_scope() as session:
        return _work(session)

