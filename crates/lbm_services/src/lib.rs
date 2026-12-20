//! lbm_services: weather sources, config, color extraction and theme export.
//! I/O lives here so lbm_core stays pure.

pub mod cache;
pub mod config;
pub mod export;
pub mod extract;
pub mod fsutil;
pub mod hysteresis;
pub mod http;
pub mod oklab;
pub mod openmeteo;
pub mod power;
pub mod service;
pub mod ukishima;
