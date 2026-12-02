# Declarative sub-operators for [Apache Datafusion](https://datafusion.apache.org/) WIP
Modern query engines keep logical plans separate from physical plans in order to create a layer of abstraction between computational semantics and execution mechanics. There are multiple advantages that this abstraction provides: 
* (1) Requested data can be validated before execution
* (2) Logical plans can be optimized to run more efficiently
* (3) A logical plan node can be mapped to one or more operators depending on the query and execution environment

Traditionally, to execute queries as fast as possible, engines are tuned to how CPUs and their memory behave. Leveraging more cores, and squeezing more performance out of each one have been central drivers in the evolution of modern query execution architectures.

The CPU is still the primary hardware platform for many engines. However, advancements in alternative hardware environments have led to a growing interest in enabling queries to run on other platforms such as GPUs, DPUs and FPGAs.


https://www.vldb.org/pvldb/vol16/p3461-jungmair.pdf
