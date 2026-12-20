# MEDULLA-NETWORK-DESIGN — Quickstart

The shortest path that shows the first slice working is the served test of the hot-path proof row.

1. Run `pytest tests/network/test_network_design_served.py::test_first_slice_journey_from_request_to_stored_record`.
2. The test submits a request for a small sensor board: a classification task over 6 sensor channels with windows of 64 samples. A device with a CPU, no accelerator and 256 KiB for weights, and the requirements memory 256 KiB, latency 20 ms and accuracy 0.9.
3. Read the returned survivors, the eliminations with their reasons and the record identifier.
4. Repeat the request with the memory bound set to 1 KiB. The call refuses `NO_CANDIDATE_FITS` and names `memory_bytes` as the limit that excludes all candidates.
