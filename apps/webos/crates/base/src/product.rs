//! Which app this is. Pley for LG TV and Pley for Xbox are one interface over two platforms; what
//! is each one's own (the words that name the device, its place in the server's list of apps, the
//! room its screen keeps at the edges) asks here.
//!
//! The app says which it is once, as it starts ([`Product::start`]); until then it is Pley for LG
//! TV. A test shows another's on its own thread alone ([`with_product`]).

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// One of the apps built from these crates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Product {
    Lg,
    Xbox,
}

static RUNNING: AtomicU8 = AtomicU8::new(Product::Lg as u8);

thread_local! {
    static OWN: Cell<Option<Product>> = const { Cell::new(None) };
}

impl Product {
    /// Every app, in the order of their numbers.
    pub const ALL: [Product; 2] = [Product::Lg, Product::Xbox];

    /// Makes this the app that runs. Called first thing, before anything asks.
    pub fn start(self) {
        RUNNING.store(self as u8, Ordering::Relaxed);
    }

    /// The app's name.
    pub fn name(self) -> &'static str {
        match self {
            Product::Lg => "Pley for LG TV",
            Product::Xbox => "Pley for Xbox",
        }
    }

    /// Its OAuth client, built into the server (`apps/server/src/oauth/builtin`).
    pub fn client_id(self) -> &'static str {
        match self {
            Product::Lg => "https://pley-media-server.github.io/pley/oauth/webos.json",
            Product::Xbox => "https://pley-media-server.github.io/pley/oauth/xbox.json",
        }
    }

    /// What an install's id starts with, before its 32 hex digits.
    pub fn id_prefix(self) -> &'static str {
        match self {
            Product::Lg => "webos-",
            Product::Xbox => "xbox-",
        }
    }
}

/// The app that runs.
pub fn product() -> Product {
    OWN.with(Cell::get).unwrap_or_else(|| Product::ALL[usize::from(RUNNING.load(Ordering::Relaxed))])
}

/// Runs `f` as `product` on this thread, then puts back what was, even when `f` panics.
pub fn with_product<T>(product: Product, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Product>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OWN.with(|own| own.set(self.0));
        }
    }
    let _restore = Restore(OWN.with(|own| own.replace(Some(product))));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_shows_another_app_alone() {
        assert_eq!(product(), Product::Lg);
        with_product(Product::Xbox, || {
            assert_eq!(product().name(), "Pley for Xbox");
            assert_eq!(std::thread::spawn(product).join().unwrap(), Product::Lg);
        });
        assert_eq!(product(), Product::Lg);
    }

    #[test]
    fn the_numbers_are_the_order() {
        for (n, p) in Product::ALL.into_iter().enumerate() {
            assert_eq!(p as usize, n);
        }
    }
}
