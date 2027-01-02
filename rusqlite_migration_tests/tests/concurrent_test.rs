// SPDX-License-Identifier: Apache-2.0
// Copyright Clément Joly and contributors.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use rusqlite::Connection;
use rusqlite_migration::{Migrations, M};

/// Set once the second connection waits for the lock held by the first one.
static WAITING: AtomicBool = AtomicBool::new(false);

fn wait_for_lock(_attempts: i32) -> bool {
    WAITING.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(1));
    true
}

// When two connections migrate the same database at the same time, each migration runs only once.
#[test]
fn concurrent_migrations_test() {
    let db_file = mktemp::Temp::new_file().unwrap();
    let mut first = Connection::open(&db_file).unwrap();
    let mut second = Connection::open(&db_file).unwrap();
    second.busy_handler(Some(wait_for_lock)).unwrap();

    let migrations = Migrations::new(vec![
        M::up("CREATE TABLE counter (n INTEGER); INSERT INTO counter VALUES (0);"),
        M::up("UPDATE counter SET n = n + 1;"),
    ]);
    migrations.to_version(&mut first, 1).unwrap();

    // The first connection is applying the last migration…
    let tx = first.transaction().unwrap();
    tx.execute_batch("UPDATE counter SET n = n + 1; PRAGMA user_version = 2;")
        .unwrap();

    thread::scope(|s| {
        // … when the second one finds that this migration is missing and waits for its turn.
        let second = s.spawn(|| migrations.to_latest(&mut second));
        while !WAITING.load(Ordering::SeqCst) && !second.is_finished() {
            thread::yield_now();
        }

        tx.commit().unwrap();
        assert_eq!(Ok(()), second.join().unwrap());
    });

    let n: i32 = first
        .query_row("SELECT n FROM counter", [], |row| row.get(0))
        .unwrap();
    assert_eq!(1, n);
}
