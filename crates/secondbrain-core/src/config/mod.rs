//! Configuration loading and persistence for categories and model settings.

pub mod categories;
pub mod settings;

pub use self::categories::{
    categories_path, default_categories_yaml, ensure_default_categories_file, load_categories_file,
    parse_categories_yaml, CategoriesFile, CategorySpec,
};
pub use self::settings::{settings_path, AppSettings};
