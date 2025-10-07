//! A [Bevy] plugin for adding support for fast, efficient arena allocators
//!
//! ## Why Arena Allocators?
//! Games and other realtime applications are notoriously performance sensitive
//! and may regularly require a large amount of short-lived but not ephemeral
//! pieces of intermediate data. Rust's tooling provides plenty of support for
//! safely using stack allocated memory, but the stack is both limited in size
//! and may not encompass the full lifetime these intermediate values may need
//! to live for. The usual solution is to rely on heap allocation to provide
//! longer lived data. However, creating a large number of small allocations
//! can be detrimental to performance, particularly from multiple threads, as
//! the global allocator typically incurs synchronization costs (e.g. mutex
//! locking, atomic overhead) on each allocation and deallocation.
//!
//! Arena allocators attempt to address these issues by allocating a
//! large block of memory up front, and then returning back a small slice
//! of that block each time a new value is allocated. Deallocation is then
//! handled en masse by resetting the arena. This can be very fast as
//! allocation can be as cheap as incrementing a pointer, and deallocation
//! may be cheap as resetting that pointer to the start.
//!
//! ## `Scratch<T>` Resources
//! The main type this crate provides is the `Scratch<T>` resource: a
//! ECS [resource] that provides a pool of thread-local arena allocators. It's
//! parameterized by a label type to keep separate groups of allocators
//! separate from each other.
//!
//! TODO: Basic usage example
//!
//! ## Threading and Parallelism
//! TODO: par_iter usage example
//!
//! ## `#[no_std]` support
//! This crate does not support `no_std` out of the box.
//!
//! [resource]: bevy_ecs::resource::Resource
#![no_std]
#![warn(missing_docs)]
#![forbid(unsafe_code)]

use bevy_app::{App, Last, Plugin};
use bevy_ecs::{define_label, prelude::ResMut, prelude::Resource, schedule::ScheduleLabel};
use bevy_platform::sync::Mutex;
use bumpalo::Bump;
use core::{marker::PhantomData, mem::MaybeUninit};
use thread_local::ThreadLocal;

/// Creates plugins for interacting with `Scratch`.
pub struct ScratchPlugin<T: AllocatorLabel>(PhantomData<fn() -> T>);

impl<T: AllocatorLabel> ScratchPlugin<T> {
    /// Creates a plugin for initializing a `Scratch<T>`, and sets it to [`release`]
    /// its allocators in the schedule labeled by `Last`.
    ///
    /// [`release`]: crate::Scratch::release
    pub fn new() -> impl Plugin {
        ScratchPluginImpl::<T, Last>::Release(Mutex::new(Some(Last)), PhantomData)
    }

    /// Creates a plugin for initializing a `Scratch<T>`, and sets it to [`reset`]
    /// its allocators in the schedule labeled by `S`.
    ///
    /// By itself, this will never release the memory allocated to the arenas until
    /// the app termintes. Periodically calling [`release`] manually on the `Scratch<T>`
    /// resource is strongly advised.
    ///
    /// [`reset`]: crate::Scratch::reset
    /// [`release`]: crate::Scratch::release
    pub fn with_reset_in<S: ScheduleLabel>(schedule: S) -> impl Plugin {
        ScratchPluginImpl::<T, S>::Reset(Mutex::new(Some(schedule)), PhantomData)
    }

    /// Creates a plugin for initializing a `Scratch<T>`, and sets it to [`release`]
    /// its allocators in the schedule labeled by `S`.
    ///
    /// [`release`]: crate::Scratch::release
    pub fn with_release_in<S: ScheduleLabel>(schedule: S) -> impl Plugin {
        ScratchPluginImpl::<T, S>::Release(Mutex::new(Some(schedule)), PhantomData)
    }
}

enum ScratchPluginImpl<T: AllocatorLabel, S: ScheduleLabel> {
    Reset(Mutex<Option<S>>, PhantomData<fn() -> (T, S)>),
    Release(Mutex<Option<S>>, PhantomData<fn() -> (T, S)>),
}

impl<T: AllocatorLabel, S: ScheduleLabel> Plugin for ScratchPluginImpl<T, S> {
    fn build(&self, app: &mut App) {
        app.init_resource::<Scratch<T>>();
        match self {
            Self::Reset(schedule, _) => app.add_systems(
                schedule.lock().unwrap().take().unwrap(),
                reset_scratch_space::<T>,
            ),
            Self::Release(schedule, _) => app.add_systems(
                schedule.lock().unwrap().take().unwrap(),
                release_scratch_space::<T>,
            ),
        };
    }
}

define_label! {
    /// A label for a given `Scratch` allocator.
    #[diagnostic::on_unimplemented(
        note = "consider annotating `{Self}` with `#[derive(AllocatorLabel)]`"
    )]
    AllocatorLabel,
    ALLOCATOR_LABEL_INTERNER
}

/// A
#[derive(Resource)]
pub struct Scratch<T: AllocatorLabel> {
    inner: ThreadLocal<Bump>,
    marker_: PhantomData<fn() -> T>,
}

impl<T: AllocatorLabel> Default for Scratch<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: AllocatorLabel> Scratch<T> {
    /// Creates a new, empty `Scratch` space.
    pub const fn new() -> Self {
        Self {
            inner: ThreadLocal::new(),
            marker_: PhantomData,
        }
    }

    /// Fetch a thread local `Arena`. If one already exists for the
    /// current thread, a reference to the same one will be fetched.
    ///
    /// This is a relatively cheap option (about the same as a thread local)
    /// access.
    pub fn fetch_arena(&self) -> Arena<'_> {
        Arena {
            allocator: self.inner.get_or_default(),
        }
    }

    /// Resets all thread local.
    ///
    /// This makes the existing allocated memory available for
    /// reuse, but does not deallocate any of the memory held
    /// back to the operating system.
    pub fn reset(&mut self) {
        for arena in &mut self.inner {
            arena.reset()
        }
    }

    /// Deallocates all of the memory held by the scratch space.
    pub fn release(&mut self) {
        drop(core::mem::take(&mut self.inner));
    }
}

/// A thread local arena allocator.
///
/// The allocator itself is `!Send` and `!Sync` and thus cannot be shared between
/// multiple threads, but the allocated values
pub struct Arena<'a> {
    allocator: &'a Bump,
}

impl<'a> Arena<'a> {
    /// Allocates space to hold one `T`.
    ///
    /// # Compile Failures
    /// This function will trigger compile time failures if `T` needs to be dropped.
    /// This may happen if `T: Drop` or contains a field that needs to be dropped.
    pub fn alloc<T>(&self, value: T) -> &'a mut T {
        const {
            assert!(!core::mem::needs_drop::<T>());
        }
        self.allocator.alloc(value)
    }

    /// Allocates space to hold up to `size` values fo `T`.
    ///
    /// # Compile Failures
    /// This function will trigger compile time failures if `T` needs to be dropped.
    /// This may happen if `T: Drop` or contains a field that needs to be dropped.
    pub fn alloc_uninit_slice<T>(&self, size: usize) -> &'a mut [MaybeUninit<T>] {
        const {
            assert!(!core::mem::needs_drop::<T>());
        }
        self.allocator
            .alloc_slice_fill_with(size, |_| MaybeUninit::uninit())
    }
}

/// A Bevy system that calls [`reset`] on the target `Scratch<T>`.
///
/// [`reset`]: crate::Scratch::reset
pub fn reset_scratch_space<T: AllocatorLabel>(mut allocator: ResMut<Scratch<T>>) {
    allocator.reset()
}

/// A Bevy system that calls [`release`] on the target `Scratch<T>`.
///
/// [`release`]: crate::Scratch::release
pub fn release_scratch_space<T: AllocatorLabel>(mut allocator: ResMut<Scratch<T>>) {
    allocator.release()
}
