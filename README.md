# Cross-Operator Execution State Reuse in [Apache Datafusion](https://datafusion.apache.org/) 
An experimental investigation into the propagation and reuse of intermediate execution state across physical operator boundaries in vectorized query engines.

## Motivation
Physical operators may discard internal execution information that downstream operators could otherwise reuse, resulting in redundant computation, data movement, and state construction.

This project investigates whether propagating row identities, hash values, lookup results, and shared state references can reduce these costs while preserving the existing vectorized execution architecture of Apache DataFusion.

The primary objective is to characterize the performance trade-offs between state propagation and recomputation, and identify the conditions under which cross-operator state reuse is beneficial. The idea is inspired by declarative sub-operators from Jungmair & Giceva (see references).

## References
- [Declarative Sub-Operators for Universal Data Processing](https://www.vldb.org/pvldb/vol16/p3461-jungmair.pdf)
- [Future-Proof Data Systems](https://www.vldb.org/pvldb/vol19/p4965-giceva.pdf)
- [A Practical Dive into Late Materialization into arrow-rs Parquet Reads](https://arrow.apache.org/blog/2025/12/11/parquet-late-materialization-deep-dive/)

