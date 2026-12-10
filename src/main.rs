#![allow(dead_code)]
#![allow(unused_imports)]

mod attacker;
mod server;
mod targets;
mod target_updater;

use rand::RngExt;
use std::{env,
    fs,
    net::{TcpListener, TcpStream},
    io::{BufReader, prelude::*},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use targets::{LinkedTargetList, Target};
use attacker::{Attacker, Faction, generate_random_initial_state};
use server::{handle_connection, ThreadPool};

const TARGETS_PATH: &str = "data/targets.tsv";
const PORT: i32 = 8888;
const THREAD_POOL_SIZE: usize = 16;

fn main() {
    let shared_api_key: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    // 2. Load targets & spawn the 6-hour-cached updater thread
    let targets = Target::load_from_tsv(TARGETS_PATH).expect("Failed to load targets from TSV");
    println!("[LOG] Loaded {} targets from {TARGETS_PATH}", targets.len());

    println!("[LOG] Awaiting client connection...");
    
    let shared_targets = Arc::new(Mutex::new(targets));
    
    // Updater thread reads the latest client-supplied key
    let updater_targets = Arc::clone(&shared_targets);
    let updater_key = Arc::clone(&shared_api_key);
    thread::spawn(move || {
        target_updater::run_updater_loop(
            updater_targets,
            updater_key,
            TARGETS_PATH.to_string(),
        );
    });

    let tcpport = format!("127.0.0.1:{}", PORT);

    let listener = TcpListener::bind(&tcpport).unwrap();
    let pool = ThreadPool::new(THREAD_POOL_SIZE);

    for stream in listener.incoming() {
        let stream = stream.unwrap();
        let conn_key = Arc::clone(&shared_api_key);
        let conn_targets = Arc::clone(&shared_targets);

        pool.execute(move || {
            handle_connection(stream, conn_key, conn_targets);
        });
    }
}
