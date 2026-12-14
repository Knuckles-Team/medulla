# Seam: the land-plan venue decision (ARBORA-WORLD-R009)

Provider: medulla MEDULLA-DECISION-ENGINE-R905
Consumer: arbora ARBORA-WORLD-R009

## Wire shape

Arbora serves `world.venue.open`, `world.venue.step` and `world.venue.state`
over the one door. Each step applies one event to the venue and calls the
engine decision: `Decide` with the land-plan rank question. The engine owns
the ranking and the facts and returns the re-ranked phase order; arbora
carries that ranking in the served envelope unchanged. The city engine
renders the envelope; the city and arbora hold no ranking.

## Refusal codes

VENUE_UNKNOWN for an unknown venue and PHASE_SET_EMPTY for an empty phase set
at the decision; INVALID_ARGUMENT and NOT_FOUND at the served door
(ARBORA-WORLD-R009).

## Authoritative types

The venue operations and the envelope: arbora `arbora/world/queries.py` and
ARBORA-WORLD-R009. The decision question and answer: the decision engine's
planned rank question beside MEDULLA-DECISION-ENGINE-R903.

## Test vectors

`tests/test_land_plan_rank_decision.py::test_each_event_re_ranks_the_phases`
(planned) holds the decision vectors; `tests/world/test_venue_served.py`
(planned, ARBORA-WORLD-R009) holds the served vectors.
