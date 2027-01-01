# Names 0.26.12: one way to crash Basecamp less

Names kept two small tables, retries while its module is busy and repairs of a registration, in a way that can crash Basecamp's Qt (6.9.2) when the same entry comes and goes many times. A test of that pattern crashes Qt; we know of nobody it happened to in Names. The tables now work in a way that passes the same test. Nothing looks different.

The module stays names 0.26.10.
