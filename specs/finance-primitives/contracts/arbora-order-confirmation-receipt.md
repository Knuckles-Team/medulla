# Seam: order confirmation receipt

Provider: arbora ARBORA-OPS-R070
Consumer: medulla MEDULLA-FINANCE-PRIMITIVES-R015.2

## Wire shape

The host serves `order.proposal.confirm` (`ARBORA-OPS-R070`), the human confirmation that produces the receipt an order carries to placement. `MEDULLA-FINANCE-PRIMITIVES-R015.2` states the invariant the receipt enforces: no execution path places an order without it, on any venue. The engine reads the receipt state at the admission boundary; the venue connector refuses placement without the receipt at its door.

## Refusal codes

`ORDER_CONFIRMATION_REQUIRED` is the door code the venue connectors carry; the admission boundary refuses without the receipt.

## Authoritative types

The admission boundary is `MEDULLA-FINANCE-PRIMITIVES-R015.1`; the receipt fields are the ones `ARBORA-OPS-R070` serves and the venue connectors check.

## Test vectors

`tests/finance_order_proposal_served.rs::placement_without_a_receipt_is_refused` proves the refusal; the host proves the receipt operation in its served suite and the venue connector proves its door refusal.
