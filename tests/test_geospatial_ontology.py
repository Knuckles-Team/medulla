"""The geospatial world-model module ships in the catalog and rolls up to the core.

The geospatial module is the rollup target every geospatial connector maps
onto: the real-world vocabulary (assets of movement, the WGS84 fix/track/
prediction record, geospatial events) placed under the core BFO layer.

Bound to MEDULLA-GEOSPATIAL-R001 (the vocabulary). The shapes (R002) bind
their tests in tests/test_geospatial_shapes.py; the engine rows R003-R005
(served spatial query, entity resolution, retention policy) bind their own
tests when they land; see specs/geospatial-world-model/test-spec.md.
"""

from __future__ import annotations

from collections import defaultdict

import pyoxigraph
import pytest

from medulla import ontology

pytestmark = [pytest.mark.no_engine]

ONE_BASE = "https://knuckles-team.github.io/ontology/"
CORE = ONE_BASE + "core#"
GEOSPATIAL = ONE_BASE + "geospatial"
MODULE_FILE = "geospatial-v1.ttl"
RDF_TYPE = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"
SUBCLASS = "http://www.w3.org/2000/01/rdf-schema#subClassOf"
DOMAIN = "http://www.w3.org/2000/01/rdf-schema#domain"
RANGE = "http://www.w3.org/2000/01/rdf-schema#range"
LABEL = "http://www.w3.org/2000/01/rdf-schema#label"
COMMENT = "http://www.w3.org/2000/01/rdf-schema#comment"
EXACT_MATCH = "http://www.w3.org/2004/02/skos/core#exactMatch"
CLOSE_MATCH = "http://www.w3.org/2004/02/skos/core#closeMatch"
DECIMAL = "http://www.w3.org/2001/XMLSchema#decimal"
INTEGER = "http://www.w3.org/2001/XMLSchema#integer"
STRING = "http://www.w3.org/2001/XMLSchema#string"
BFO = "http://purl.obolibrary.org/obo/BFO_"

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

# class -> declared BFO or core parent the module asserts.
PLACEMENT = {
    "Aircraft": BFO + "0000004",
    "Vessel": BFO + "0000004",
    "SpaceObject": BFO + "0000004",
    "GroundStation": BFO + "0000004",
    "Camera": BFO + "0000004",
    "Datacenter": BFO + "0000004",
    "Dam": BFO + "0000004",
    "SubmarineCable": BFO + "0000004",
    "Airport": CORE + "Place",
    "Corridor": CORE + "Place",
    "Airspace": CORE + "Place",
    "Fix": CORE + "Observation",
    "Track": BFO + "0000031",
    "Prediction": BFO + "0000031",
    "ForecastCone": CORE + "Prediction",
    "CoverageVolume": BFO + "0000031",
    "EarthquakeEvent": CORE + "Event",
    "WildfireEvent": CORE + "Event",
    "SpaceLaunchEvent": CORE + "Event",
    "CycloneAdvisoryEvent": CORE + "Event",
}

# property -> (domain, range) the module asserts.
PROPERTY_SHAPE = {
    "geoLatitude": (CORE + "Fix", DECIMAL),
    "geoLongitude": (CORE + "Fix", DECIMAL),
    "geoAltitudeMetres": (CORE + "Fix", DECIMAL),
    "courseOverGround": (CORE + "Fix", DECIMAL),
    "speedOverGround": (CORE + "Fix", DECIMAL),
    "fixSequence": (CORE + "Fix", INTEGER),
    "hasTrack": (BFO + "0000004", CORE + "Track"),
    "hasFix": (CORE + "Track", CORE + "Fix"),
    "predictedFor": (CORE + "Prediction", BFO + "0000001"),
    "ofCamera": (CORE + "CoverageVolume", CORE + "Camera"),
    "registeredMark": (BFO + "0000004", STRING),
    "operatedBy": (BFO + "0000004", BFO + "0000001"),
    "basedAt": (BFO + "0000004", CORE + "Place"),
    "eventMagnitude": (CORE + "Event", DECIMAL),
    "estimateKind": (BFO + "0000001", STRING),
}


def _term_value(obj: object) -> str:
    return obj.value if hasattr(obj, "value") else str(obj)


def _module_facts() -> dict[str, dict[str, set[str]]]:
    """subject -> predicate -> object values, for the module Turtle (named subjects)."""

    facts: dict[str, dict[str, set[str]]] = defaultdict(lambda: defaultdict(set))
    for triple in pyoxigraph.parse(
        ontology.read(MODULE_FILE), format=pyoxigraph.RdfFormat.TURTLE
    ):
        if isinstance(triple.subject, pyoxigraph.NamedNode):
            facts[triple.subject.value][triple.predicate.value].add(
                _term_value(triple.object)
            )
    return facts


# spec: MEDULLA-GEOSPATIAL-R001
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R001")
def test_module_is_registered_in_the_catalog() -> None:
    assert MODULE_FILE in ontology.names()
    assert GEOSPATIAL in ontology.catalog_order(), "the catalog must load the module"
    assert ontology.module_files()[GEOSPATIAL] == MODULE_FILE


# spec: MEDULLA-GEOSPATIAL-R001
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R001")
def test_every_class_exists_with_a_label_and_comment() -> None:
    facts = _module_facts()
    declared = {
        subject
        for subject, predicates in facts.items()
        if predicates[RDF_TYPE]
        & {
            "http://www.w3.org/2002/07/owl#Class",
            "http://www.w3.org/2000/01/rdf-schema#Class",
        }
    }
    missing = [name for name in CLASSES if CORE + name not in declared]
    assert not missing, f"classes the module must declare: {missing}"
    for name in CLASSES:
        subject = CORE + name
        assert LABEL in facts[subject], f"{name} needs a label"
        assert COMMENT in facts[subject], f"{name} needs a comment"


# spec: MEDULLA-GEOSPATIAL-R001
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R001")
def test_classes_are_placed_under_the_core_hierarchy() -> None:
    facts = _module_facts()
    for name, parent in PLACEMENT.items():
        parents = facts[CORE + name][SUBCLASS]
        assert parent in parents, f"{name} must be placed under {parent}, got {parents}"


# spec: MEDULLA-GEOSPATIAL-R001
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R001")
def test_coordinates_map_to_wgs84_and_observations_to_sosa() -> None:
    facts = _module_facts()
    geo = "http://www.w3.org/2003/01/geo/wgs84_pos#"
    for name, match in (
        ("geoLatitude", "lat"),
        ("geoLongitude", "long"),
        ("geoAltitudeMetres", "alt"),
    ):
        assert geo + match in facts[CORE + name][EXACT_MATCH], (
            f"{name} must exact-match wgs84:{match}"
        )
    assert (
        "http://www.w3.org/ns/sosa/Observation" in facts[CORE + "Fix"][CLOSE_MATCH]
    ), "Fix must close-match sosa:Observation"


# spec: MEDULLA-GEOSPATIAL-R001
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R001")
def test_property_domains_and_ranges_hold() -> None:
    facts = _module_facts()
    for name, (domain, value_range) in PROPERTY_SHAPE.items():
        subject = CORE + name
        assert facts[subject][DOMAIN] == {domain}, f"{name} domain must be {domain}"
        assert facts[subject][RANGE] == {value_range}, (
            f"{name} range must be {value_range}"
        )


# spec: MEDULLA-GEOSPATIAL-R001
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R001")
def test_no_parallel_city_or_weather_model() -> None:
    """The city space (worldview) and weather (environment) stay single-authority."""

    facts = _module_facts()
    for name in (
        "District",
        "Building",
        "Room",
        "Street",
        "CityPresence",
        "WeatherEvent",
        "WeatherSystem",
    ):
        assert CORE + name not in facts, (
            f"the geospatial module must not re-declare :{name}"
        )
    for name in ("District", "WeatherEvent"):
        owners = [
            module
            for module, body in ontology.files()
            if not module.endswith(ontology.SHAPES_SUFFIX)
            and f":{name} a owl:Class" in body.decode()
        ]
        assert len(owners) == 1, (
            f":{name} must have exactly one declaring module, got {owners}"
        )


# spec: MEDULLA-GEOSPATIAL-R001
@pytest.mark.spec("MEDULLA-GEOSPATIAL-R001")
def test_the_module_never_tracks_a_person() -> None:
    """The ethics boundary: no class and no property domain or range is :Person."""

    facts = _module_facts()
    person = CORE + "Person"
    for subject, predicates in facts.items():
        assert person not in predicates[SUBCLASS], (
            f"{subject} must not subclass :Person"
        )
        assert person not in predicates[DOMAIN], (
            f"{subject} must not have :Person domain"
        )
        assert person not in predicates[RANGE], f"{subject} must not have :Person range"
