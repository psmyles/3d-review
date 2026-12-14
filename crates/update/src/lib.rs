//! 3D Review's updater: app-update with 3D Review's identity.
//!
//! The viewer calls [`at_launch`] when it starts; on an installed copy that writes
//! `system.toml` beside it if it isn't there and starts
//! `review3d-update.exe --background`, which waits a little and checks the GitHub
//! releases at most once a day. See app-update's README.

/// 3D Review, as its updater knows it. Every value comes from `product.json`
/// (build.rs).
pub static APP: app_update::App = app_update::App {
    name: env!("REVIEW_PRODUCT_NAME"),
    version: env!("REVIEW_VERSION"),
    homepage: env!("REVIEW_HOMEPAGE"),
    asset: env!("REVIEW_UPDATE_ASSET"),
    updater: env!("REVIEW_UPDATE_EXE"),
};

/// Starts the updater in the background, off the calling thread. Does nothing on
/// a dev build, off Windows, or where `system.toml` turns updates off.
pub fn at_launch() {
    app_update::at_launch(&APP);
}
