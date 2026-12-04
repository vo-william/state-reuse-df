# Declarative sub-operators for [Apache Datafusion](https://datafusion.apache.org/) 
An experiment in decomposing physical operators in Apache DataFusion into smaller, declarative sub-operators, and measuring what that costs and buys in a vectorized engine.

## Motivation
Modern query engines keep logical plans separate from physical plans in order to create a layer of abstraction between computational semantics and execution mechanics. There are multiple advantages that this abstraction provides: 
* (1) Requested data can be validated before execution
* (2) Logical plans can be optimized to run more efficiently
* (3) A logical plan node can be mapped to one or more operators depending on the query and execution environment

Traditionally, to execute queries as fast as possible, engines are tuned to how CPUs and their memory behave. Leveraging more cores, and squeezing more performance out of each one have been central drivers in the evolution of modern query execution architectures.

The CPU is still the primary hardware platform for many engines. However, advancements in alternative hardware environments have led to a growing interest in enabling queries to run on other platforms such as GPUs, DPUs and FPGAs, and using fast interconnects such as RDMA, CXL and NVLink.

The problem is that the physical layer is where all of that hardware-specific tuning lives. A physical operator like a hash join hard-codes decisions about partitioning, data structure layout, where state lives and how work is parallelized. Supporting a new hardware target therefore usually means reimplementing each operator for that target

## References
- [Declarative Sub-Operators for Universal Data Processing](https://www.vldb.org/pvldb/vol16/p3461-jungmair.pdf)
- [Future-Proof Data Systems](https://www.vldb.org/pvldb/vol19/p4965-giceva.pdf)

