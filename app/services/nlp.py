"""NLP module: spaCy entity/keyword extraction.

Extracts named entities and keywords from a transcript. Falls back to a
simple rule-based extractor if spaCy or its model is unavailable.
"""

from __future__ import annotations

import logging
from typing import List, Optional

from app.core.config import settings

logger = logging.getLogger("uncle_roger.nlp")

_nlp = None
_load_error: Optional[str] = None


def _load():
    global _nlp, _load_error
    if _load_error is not None:
        return
    if _nlp is not None:
        return
    try:
        import spacy

        _nlp = spacy.load(settings.SPACY_MODEL)
        logger.info("spaCy model loaded: %s", settings.SPACY_MODEL)
    except Exception as exc:  # graceful degradation
        _load_error = str(exc)
        logger.warning("spaCy unavailable (%s); using rule-based keywords", exc)


def extract_keywords(text: str) -> List[dict]:
    """Extract entities/keywords from text.

    Returns a list of {"text": str, "label": str}.
    """
    _load()

    if _nlp is not None:
        try:
            doc = _nlp(text)
            return [{"text": ent.text, "label": ent.label_} for ent in doc.ents]
        except Exception as exc:  # pragma: no cover - defensive
            logger.warning("spaCy extraction failed: %s", exc)

    # Fallback: simple keyword extraction (capitalized words, then short words).
    words = [w.strip(".,!?:;\"'") for w in text.split() if w.strip(".,!?:;\"'")]
    caps = [w for w in words if w and w[0].isupper()]
    keywords = caps if caps else words[:5]
    return [{"text": k, "label": "KEYWORD"} for k in keywords]

