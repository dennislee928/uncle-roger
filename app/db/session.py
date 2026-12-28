"""SQLAlchemy session factory.

SQLite is the default engine. When ``DATABASE_URL`` points at PostgreSQL the
same session factory is used - only the connection string changes.
"""

from __future__ import annotations

from contextlib import contextmanager
from typing import Generator, Optional

from sqlalchemy import create_engine
from sqlalchemy.engine import Engine
from sqlalchemy.orm import Session, sessionmaker

from app.core.config import settings
from app.db.models import Base

_engine: Optional[Engine] = None
_SessionLocal: Optional[sessionmaker] = None


def get_engine() -> Engine:
    global _engine
    if _engine is None:
        connect_args = {}
        if settings.DATABASE_URL.startswith("sqlite"):
            connect_args["check_same_thread"] = False
        _engine = create_engine(
            settings.DATABASE_URL,
            connect_args=connect_args,
            pool_pre_ping=True,
        )
    return _engine


def get_session_local() -> sessionmaker:
    global _SessionLocal
    if _SessionLocal is None:
        _SessionLocal = sessionmaker(bind=get_engine(), autoflush=False, autocommit=False)
    return _SessionLocal


def get_db() -> Generator[Session, None, None]:
    """FastAPI dependency that yields a request-scoped SQLAlchemy session."""
    db = get_session_local()()
    try:
        yield db
    finally:
        db.close()


def init_db(engine: Optional[Engine] = None) -> Engine:
    """Create all tables. Idempotent."""
    eng = engine or get_engine()
    Base.metadata.create_all(bind=eng)
    return eng


@contextmanager
def session_scope() -> Generator[Session, None, None]:
    """Transactional context manager for service-layer use outside FastAPI."""
    db = get_session_local()()
    try:
        yield db
        db.commit()
    except Exception:
        db.rollback()
        raise
    finally:
        db.close()
