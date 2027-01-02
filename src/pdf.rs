//! The built-in PDF viewer: reading PDF files and drawing their pages (PDF 32000-1:2008).

pub mod ccitt;
pub mod cff;
pub mod color;
pub mod crypt;
pub mod doc;
pub mod file;
pub mod filter;
pub mod font;
pub mod form;
pub mod function;
mod group;
mod icc;
pub mod image;
pub mod jbig2;
mod jbig2huff;
pub mod jpx;
mod jpxbits;
pub mod looks;
mod mesh;
pub mod names;
pub mod object;
pub mod render;
pub mod save;
pub mod sfnt;
pub mod shade;
pub mod type1;
pub mod view;

#[cfg(test)]
mod tests;
