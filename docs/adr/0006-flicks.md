# ADR-0006: Integer flick time

Status: accepted (2026-11-29)

Time is `i64` flicks (1/705 600 000 s). All frame rates in PLAN §6.1 and sample rates
22.05k/32k/44.1k/48k/96k divide a second exactly (unit-tested). Conversions use i128
intermediates with floor division. One hour ≈ 2.5e12 flicks, far below 2^53, so JSON numbers
are exact in JavaScript; the TS bindings type `Time` as `number`.
