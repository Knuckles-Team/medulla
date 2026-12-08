"""The geospatial shapes make the record structural.

Bound to MEDULLA-GEOSPATIAL-R002 (shapes and the honesty flag): the shapes
target only geospatial classes, a fix shape requires its coordinates and
time, and the estimate flag is shape-checked with exactly the three kinds.
Companion to tests/test_geospatial_ontology.py (the vocabulary, R001).
"""

from __future__ import annotations

from collections import defaultdict
from functools import cache

import pyoxigraph
import pytest

from medulla import ontology

pytestmark = [pytest.mark.no_engine]

CORE = "https://knuckles-team.github.io/ontology/core#"
SHAPES_FILE = "geospatial-v1.shapes.ttl"
SH = "http://www.w3.org/ns/shacl#"
TARGET_CLASS = SH + "targetClass"
TARGET_SUBJECTS_OF = SH + "targetSubjectsOf"
SHAPE_PROPERTY = SH + "property"
SHAPE_PATH = SH + "path"
SHAPE_MIN_COUNT = SH + "minCount"
RDF_FIRST = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first"
RDF_REST = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest"

CLASSES = (
    "Aircraft",
    "Vessel",
    "SpaceObject",
    "GroundStation",
    "Camera",
    "Datacenter",
    "Dam",
    "SubmarineCable",
    "Airport",
    "Corridor",
    "Airspace",
    "Fix",
    "Track",
    "Prediction",
    "ForecastCone",
    "CoverageVolume",
    "EarthquakeEvent",
    "WildfireEvent",
    "SpaceLaunchEvent",
    "CycloneAdvisoryEvent",
)


def _term_value(obj: object) -> str:
    return obj.value if hasattr(obj, "value") else str(obj)


@cache
def _shape_triples() -> tuple[pyoxigraph.Triple, ...]:
    """The shapes file parsed ONCE.

    pyoxigraph assigns fresh blank-node labels on every parse, so a
    re-parse per call would break the cross-call blank-node matching the
    sh:path / sh:in collection walkers below rely on.
    """
    return tuple(
        pyoxigraph.parse(ontology.read(SHAPES_FILE), format=pyoxigraph.RdfFormat.TURTLE)
    )


def _shape_for_class(class_iri: str) -> object:
    for triple in _shape_triples():
        if (
            triple.predicate.value == TARGET_CLASS
            and _term_value(triple.object) == class_iri
        ):
            return triple.subject
    raise AssertionError(f"no shape targets {class_iri}")


def _property_nodes(shape: object) -> list[object]:
    return [
        triple.object
        for triple in _shape_triples()
        if _term_value(triple.subject) == _term_value(shape)
        and triple.predicate.value == SHAPE_PROPERTY
        and not isinstance(triple.object, pyoxigraph.NamedNode)
    ]


def _required_paths(shape: object) -> set[str]:
    """The sh:path IRIs of the shape's property nodes that carry sh:minCount 1."""

    required: set[str] = set()
    for node in _property_nodes(shape):
        predicates: dict[str, set[str]] = defaultdict(set)
        for triple in _shape_triples():
            if _term_value(triple.subject) == _term_value(node):
                predicates[triple.predicate.value].add(_term_value(triple.object))
        if "1" in predicates.get(SHAPE_MIN_COUNT, set()) and SHAPE_PATH in predicates:
            required.update(predicates[SHAPE_PATH])
    return required


def _collection_values(head: object) -> set[str]:
    """The literals of an RDF list, walked from the blank node that heads it."""

    values: set[str] = set()
    triples = _shape_triples()
    node: object = head
    while isinstance(node, pyoxigraph.BlankNode):
        values.update(
            _term_value(triple.object)
            for triple in triples
            if triple.subject == node and triple.predicate.value == RDF_FIRST
        )
        rests = [
            triple.object
            for triple in triples
            if triple.subject == node and triple.predicate.value == RDF_REST
        ]
        node = rests[0] if rests else None
    return values


# spec: MEDULLA-GEOSPATIAL-R002
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R002")
def test_shapes_target_the_geospatial_classes() -> None:
    owned = {CORE + name for name in CLASSES}
    targeted = {
        _term_value(triple.object)
        for triple in _shape_triples()
        if triple.predicate.value == TARGET_CLASS
    }
    assert targeted, "the shapes file must target geospatial classes"
    assert targeted <= owned, (
        f"shapes target non-geospatial classes: {targeted - owned}"
    )
    for name in (
        "Fix",
        "Track",
        "Prediction",
        "CoverageVolume",
        "EarthquakeEvent",
        "Aircraft",
    ):
        assert CORE + name in targeted, f"no shape targets :{name}"


# spec: MEDULLA-GEOSPATIAL-R002
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R002")
def test_a_fix_shape_requires_its_coordinates_and_time() -> None:
    required = _required_paths(_shape_for_class(CORE + "Fix"))
    assert CORE + "geoLatitude" in required, "a fix must require geoLatitude"
    assert CORE + "geoLongitude" in required, "a fix must require geoLongitude"
    assert CORE + "observedAt" in required, "a fix must require observedAt"


# spec: MEDULLA-GEOSPATIAL-R002
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R002")
def test_estimate_flag_is_shape_checked_with_three_kinds() -> None:
    subjects_of = {
        _term_value(triple.object)
        for triple in _shape_triples()
        if triple.predicate.value == TARGET_SUBJECTS_OF
    }
    assert CORE + "estimateKind" in subjects_of, (
        "the estimate flag must be shape-checked"
    )
    heads = [
        triple.object
        for triple in _shape_triples()
        if triple.predicate.value == SH + "in"
    ]
    kinds: set[str] = set()
    for head in heads:
        kinds |= _collection_values(head)
    assert {"observed", "estimated", "derived"} <= kinds, (
        f"the estimate flag must allow the three kinds, got {kinds}"
    )
