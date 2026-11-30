# ADR-0011: Real-time audio safety

Status: accepted (2026-11-29)

The output callback only copies from a lock-free SPSC ring (`rtrb`); it performs no
allocation, locking or syscalls. A mixer thread renders 512-frame blocks ~100 ms ahead.
