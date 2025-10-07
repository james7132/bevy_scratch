A [Bevy] plugin for adding support for fast, efficient arena allocators

> [!WARNING]
> This crate is strictly for experimentation. I would like to upstream
> this properly into Bevy proper to take advantage of it within first-party
> crates. There is currently no plan to publish this to crates.io.

## Why Arena Allocators?
Games and other realtime applications are notoriously performance sensitive
and may regularly require a large amount of short-lived but not ephemeral
pieces of intermediate data. Rust's tooling provides plenty of support for
safely using stack allocated memory, but the stack is both limited in size
and may not encompass the full lifetime these intermediate values may need
to live for. The usual solution is to rely on heap allocation to provide
longer lived data. However, creating a large number of small allocations
can be detrimental to performance, particularly from multiple threads, as
the global allocator typically incurs synchronization costs (e.g. mutex
locking, atomic overhead) on each allocation and deallocation.
Arena allocators attempt to address these issues by allocating a
large block of memory up front, and then returning back a small slice
of that block each time a new value is allocated. Deallocation is then
handled en masse by resetting the arena. This can be very fast as
allocation can be as cheap as incrementing a pointer, and deallocation
may be cheap as resetting that pointer to the start.

## `Scratch<T>` Resources
The main type this crate provides is the `Scratch<T>` resource: a
ECS [resource] that provides a pool of thread-local arena allocators. It's
parameterized by a label type to keep separate groups of allocators
separate from each other.
TODO: Basic usage example

## Threading and Parallelism
TODO: par_iter usage example

## `#[no_std]` support
This crate does not support `no_std` out of the box.

# TODO
 - [ ] Experiment with approaches to enabling values to be shared within
       a schedule.
 - [ ] Explore other options for the backing arena allocator
   - [ ] BlinkAlloc
   - [ ] VirtualAlloc/mmap-based options
- [ ] Implement the currently unstable `Allocator` trait
