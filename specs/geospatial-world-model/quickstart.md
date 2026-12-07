# MEDULLA-GEOSPATIAL quickstart

Governing spec: [spec.md](spec.md).

## Read the module

```python
from medulla import ontology

# The catalog loads the module beside the existing vocabulary modules.
assert "https://knuckles-team.github.io/ontology/geospatial" in ontology.catalog_order()

# The module and its shapes ship in the wheel.
module = ontology.read("geospatial-v1.ttl")
shapes = ontology.read("geospatial-v1.shapes.ttl")

# The module map resolves the IRI to its file.
assert (
    ontology.module_files()["https://knuckles-team.github.io/ontology/geospatial"]
    == "geospatial-v1.ttl"
)
```

## Map a connector stream onto the vocabulary

A connector declares each ingest stream's target class through its
`ontology_class` hint (the world-reference pattern). Geospatial streams map
onto this module's classes:

| Stream | Class |
|---|---|
| transponder fixes | `:Fix` on a `:Track` of an `:Aircraft` |
| AIS positions | `:Fix` on a `:Track` of a `:Vessel` |
| element sets | `:SpaceObject` + propagated `:Prediction` |
| seismic reports | `:EarthquakeEvent` |
| thermal alerts | `:WildfireEvent` |
| storm advisories | `:CycloneAdvisoryEvent` + `:ForecastCone` |
| launch reports | `:SpaceLaunchEvent` |
| camera catalogs | `:Camera` + `:CoverageVolume` (estimated) |

Rules the mapping must hold (enforced by the shapes and the connector gate):

1. Never redeclare a domain class — map onto the class this module or
   environment/life/nutrition already owns.
2. Every estimated geometry carries `estimateKind` "estimated" with the
   method named; observed facts are never relabelled.
3. Registration marks are source literals; operators are organizations.
4. People are not a query type: no stream maps onto a person class.

See [contracts/connector-geospatial-mapping.md](contracts/connector-geospatial-mapping.md)
for the seam contract the connector repos consume.

## Run the checks

```bash
pytest tests/test_geospatial_ontology.py tests/test_geospatial_shapes.py -v   # the bound tests
pytest tests/test_core_ontology_closed.py -v          # the core-closed gate
```

Both are `no_engine` static tests: no build, no server.
