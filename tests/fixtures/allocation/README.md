# Synthetic proc/sys allocation fixtures

These are synthetic filesystem maps, never captured machine data. Tests write each
map beneath a disposable temporary root; production discovery uses `/` read-only.

- `v2-sparse-smt.json`: sparse logical IDs including 1032, interleaved SMT2,
  a 1.50001-CPU leaf under a 1.5-CPU parent with a different period, heterogeneous
  exposed capacity classes, cache context, and a 4-GiB ancestor memory ceiling.
- `v1-split.json`: separate CPU/cpuset/memory mounts, inherited configured cpuset,
  0.5-CPU ancestor, unlimited CPU leaf and large numeric v1 memory sentinel.

Tests mutate these maps to cover SMT4, restricted siblings, sockets/NUMA,
ARM-style missing die data, sentinel/default/contradictory topology, escaped
mounts, namespaces, empty masks, online changes, unknown/error/malformed limits,
hybrid controllers, exact rational boundaries and allocation changes. They verify
the unchanged v1 floor/placement policy separately. Runtime affinity testing pins
only a temporary thread to an already allowed CPU, then verifies caller affinity.
No tests set quotas, change host settings or establish empirical calibration.
