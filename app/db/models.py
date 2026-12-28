"""SQLAlchemy models for the Uncle Roger patient-interaction workflow.

Encrypted columns hold sensitive patient data (transcript, keywords, assessment
result, summary). The ``patient_consent`` table records the three consent gates.
"""

from __future__ import annotations

from datetime import datetime
from typing import Optional

from sqlalchemy import (
    Boolean,
    Column,
    DateTime,
    ForeignKey,
    Integer,
    String,
    Text,
)
from sqlalchemy.orm import declarative_base, relationship

Base = declarative_base()


class PatientConsent(Base):
    """Records the three "If patient agreed" consent gates."""

    __tablename__ = "patient_consent"

    id = Column(Integer, primary_key=True, index=True)
    consent_type = Column(String(50), nullable=False, index=True)  # consent_1 | consent_2 | consent_3
    granted = Column(Boolean, nullable=False, default=False)
    created_at = Column(DateTime, default=datetime.utcnow, nullable=False)


class Transcript(Base):
    """Transcribed voice input (STT output)."""

    __tablename__ = "transcripts"

    id = Column(Integer, primary_key=True, index=True)
    session_id = Column(String(128), nullable=False, index=True)
    transcript = Column(Text, nullable=True)  # AES-256 encrypted
    created_at = Column(DateTime, default=datetime.utcnow, nullable=False)

    keywords = relationship("Keyword", back_populates="transcript", cascade="all, delete-orphan")


class Keyword(Base):
    """NLP-extracted keyword / entity associated with a transcript."""

    __tablename__ = "keywords"

    id = Column(Integer, primary_key=True, index=True)
    transcript_id = Column(Integer, ForeignKey("transcripts.id"), nullable=False, index=True)
    keyword = Column(String(255), nullable=True)   # AES-256 encrypted
    label = Column(String(50), nullable=True)
    created_at = Column(DateTime, default=datetime.utcnow, nullable=False)

    transcript = relationship("Transcript", back_populates="keywords")


class Image(Base):
    """Generated / refined image record."""

    __tablename__ = "images"

    id = Column(Integer, primary_key=True, index=True)
    session_id = Column(String(128), nullable=False, index=True)
    prompt = Column(Text, nullable=True)
    image_url = Column(Text, nullable=True)
    satisfied = Column(Boolean, nullable=False, default=False)
    created_at = Column(DateTime, default=datetime.utcnow, nullable=False)


class Assessment(Base):
    """Multimodal classification / assessment result."""

    __tablename__ = "assessments"

    id = Column(Integer, primary_key=True, index=True)
    session_id = Column(String(128), nullable=False, index=True)
    model_used = Column(String(50), nullable=True)  # xgboost | svm | rule | qsvm | qnn
    result = Column(Text, nullable=True)  # AES-256 encrypted JSON
    created_at = Column(DateTime, default=datetime.utcnow, nullable=False)


class Summary(Base):
    """GPT-generated personalized summary."""

    __tablename__ = "summaries"

    id = Column(Integer, primary_key=True, index=True)
    session_id = Column(String(128), nullable=False, index=True)
    summary = Column(Text, nullable=True)  # AES-256 encrypted
    created_at = Column(DateTime, default=datetime.utcnow, nullable=False)


class QuantumResult(Base):
    """Optional IBM Qiskit quantum computation result."""

    __tablename__ = "quantum_results"

    id = Column(Integer, primary_key=True, index=True)
    session_id = Column(String(128), nullable=False, index=True)
    result = Column(Text, nullable=True)  # AES-256 encrypted JSON
    created_at = Column(DateTime, default=datetime.utcnow, nullable=False)
