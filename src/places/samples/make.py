"""Makes the databases in this folder, for the tests of places::sqlite and places::others.

Everything in them is made up. They are laid out as Chrome, Firefox and Safari lay out theirs.
Run it in this folder to make them again.
"""
import os
import shutil
import sqlite3

AT = 1_780_000_000  # The time of the latest visit, in seconds since 1970.


def fresh(name, *pragmas):
    for end in ("", "-wal", "-shm", "-journal"):
        if os.path.exists(name + end):
            os.remove(name + end)
    db = sqlite3.connect(name, isolation_level=None)
    for p in pragmas:
        db.execute("PRAGMA " + p)
    return db


def kinds(name, encoding):
    db = fresh(name, "page_size=512", f"encoding='{encoding}'")
    db.execute("BEGIN")
    db.execute("CREATE TABLE kinds (id INTEGER PRIMARY KEY, n INT, t TEXT, r REAL, b BLOB, none)")
    db.execute("CREATE INDEX an_index ON kinds (n)")
    n = [0, 1, -1, 127, -128, 300, -70_000, 1 << 40, -(1 << 63), (1 << 63) - 1]
    for i in range(1, 301):
        if i == 291:
            db.execute("ALTER TABLE kinds ADD COLUMN later TEXT")
        t = "long é " * (2 * i) if i in (100, 200) else f"row {i} \U0001F310"
        row = [i, n[i % 10], t, i / 4 + 0.1, bytes([i % 256] * 3), None] + (["late"] if i > 290 else [])
        db.execute(f"INSERT INTO kinds VALUES ({','.join('?' * len(row))})", row)
    db.execute("COMMIT")
    db.close()


def log(name):
    db = fresh("tmp.db", "page_size=512", "journal_mode=WAL", "wal_autocheckpoint=0")
    db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, v INT)")
    db.executemany("INSERT INTO t VALUES (?, ?)", [(i, i) for i in range(1, 201)])
    db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    db.execute("BEGIN")
    db.execute("UPDATE t SET v = -7 WHERE id = 7")
    db.executemany("INSERT INTO t VALUES (?, ?)", [(i, i) for i in range(201, 301)])
    db.execute("COMMIT")
    db.execute("BEGIN")
    db.executemany("INSERT INTO t VALUES (?, ?)", [(i, i) for i in range(301, 311)])
    db.execute("COMMIT")
    # As they are while the other browser still has them open.
    shutil.copy("tmp.db", name)
    shutil.copy("tmp.db-wal", name + "-wal")
    db.close()
    os.remove("tmp.db")


def chrome(name):
    db = fresh(name, "page_size=1024")
    t = lambda ago: (AT - ago + 11_644_473_600) * 1_000_000 + 123_456
    db.execute("BEGIN")
    db.execute("CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR)")
    db.execute("CREATE TABLE urls(id INTEGER PRIMARY KEY AUTOINCREMENT,url LONGVARCHAR,title LONGVARCHAR,visit_count INTEGER DEFAULT 0 NOT NULL,typed_count INTEGER DEFAULT 0 NOT NULL,last_visit_time INTEGER NOT NULL,hidden INTEGER DEFAULT 0 NOT NULL)")
    db.execute("CREATE TABLE visits(id INTEGER PRIMARY KEY AUTOINCREMENT,url INTEGER NOT NULL,visit_time INTEGER NOT NULL,from_visit INTEGER,transition INTEGER DEFAULT 0 NOT NULL,segment_id INTEGER,visit_duration INTEGER DEFAULT 0 NOT NULL,incremented_omnibox_typed_score BOOLEAN DEFAULT FALSE NOT NULL)")
    urls = [
        (1, "https://news.example/", "News <of> today", 0),
        (2, "https://Mail.example/inbox", "Inbox\n(3)", 0),
        (3, "https://hidden.example/frame", "Hidden", 1),
        (4, "https://short.example/go", "", 0),
        (5, "chrome://settings/", "Settings", 0),
        (6, "javascript:alert(1)", "Script", 0),
        (7, "https://long.example/?q=" + "x" * 5000, "Long", 0),
        (8, "file:///C:/papers/one.html", "One", 0),
        (9, "not an address", "Nothing", 0),
    ]
    for i, url, title, hidden in urls:
        db.execute("INSERT INTO urls VALUES (?,?,?,1,0,?,?)", (i, url, title, t(0), hidden))
    whole = 0x30000000
    visits = [
        (1, 100, 1 | whole), (1, 90, 8 | whole), (2, 80, 2 | whole), (3, 70, 0 | whole),
        (4, 60, 0 | 0x10000000), (1, 60, 0 | 0x20000000 - 0x100000000 + 0x80000000), (5, 50, 1 | whole), (6, 49, 1 | whole),
        (7, 40, 5 | whole), (8, 30, 7 | whole), (2, 20, 3 | whole), (2, 19, 10 | whole), (9, 18, whole), (99, 17, whole),
        (2, 200 * 86400, whole), (1, -400 * 86400, whole), (2, 0, whole),
    ]
    for url, ago, how in visits:
        db.execute("INSERT INTO visits(url,visit_time,from_visit,transition) VALUES (?,?,0,?)", (url, t(ago), how))
    db.execute("COMMIT")
    db.close()


def firefox(name):
    db = fresh(name, "page_size=1024")
    t = lambda ago: (AT - ago) * 1_000_000 + 999_999
    db.execute("BEGIN")
    db.execute("CREATE TABLE moz_places (   id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, rev_host LONGVARCHAR, visit_count INTEGER DEFAULT 0, hidden INTEGER DEFAULT 0 NOT NULL, typed INTEGER DEFAULT 0 NOT NULL, frecency INTEGER DEFAULT -1 NOT NULL, last_visit_date INTEGER , guid TEXT, foreign_count INTEGER DEFAULT 0 NOT NULL, url_hash INTEGER DEFAULT 0 NOT NULL )")
    db.execute("CREATE TABLE moz_historyvisits (  id INTEGER PRIMARY KEY, from_visit INTEGER, place_id INTEGER, visit_date INTEGER, visit_type INTEGER, session INTEGER, source INTEGER DEFAULT 0 NOT NULL, triggeringPlaceId INTEGER)")
    db.execute("CREATE TABLE moz_bookmarks (  id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER DEFAULT NULL, parent INTEGER, position INTEGER, title LONGVARCHAR, keyword_id INTEGER, folder_type TEXT, dateAdded INTEGER, lastModified INTEGER, guid TEXT, syncStatus INTEGER NOT NULL DEFAULT 0, syncChangeCounter INTEGER NOT NULL DEFAULT 1)")
    db.execute("CREATE TABLE moz_keywords (  id INTEGER PRIMARY KEY AUTOINCREMENT, keyword TEXT UNIQUE, place_id INTEGER, post_data TEXT)")
    places = [
        (1, "https://fox.example/", "Fox", 0), (2, "https://fox.example/den", None, 0), (3, "https://hidden.example/", "Hidden", 1),
        (4, "about:config", "Config", 0), (5, "https://find.example/?q=%s", "Find", 0), (6, "place:sort=8", "Recent", 0),
        (7, "https://form.example/", "Form", 0), (8, "javascript:void(0)", "Gadget", 0),
    ]
    for i, url, title, hidden in places:
        db.execute("INSERT INTO moz_places(id,url,title,hidden) VALUES (?,?,?,?)", (i, url, title, hidden))
    for place, ago, kind in [(1, 100, 2), (2, 90, 1), (1, 80, 3), (3, 70, 1), (4, 60, 2), (1, 50, 4), (1, 40, 8), (1, 30, 9), (2, 20, 7), (2, 10, 5), (2, 9, 0)]:
        db.execute("INSERT INTO moz_historyvisits(from_visit,place_id,visit_date,visit_type) VALUES (0,?,?,?)", (place, t(ago), kind))
    marks = [
        (1, 2, None, 0, 0, "", "root________"), (2, 2, None, 1, 0, "menu", "menu________"), (3, 2, None, 1, 1, "toolbar", "toolbar_____"),
        (4, 2, None, 1, 2, "tags", "tags________"), (5, 2, None, 1, 3, "unfiled", "unfiled_____"), (6, 2, None, 1, 4, "mobile", "mobile______"),
        (10, 1, 2, 3, 2, "The den", "a"), (11, 1, 1, 3, 0, "The fox", "b"), (12, 3, None, 3, 1, None, "c"), (13, 2, None, 3, 3, "Folder", "d"),
        (14, 1, 5, 13, 0, "Find", "e"), (15, 1, 6, 13, 1, "Recent", "f"), (16, 1, 7, 2, 0, "Form", "g"), (17, 1, 8, 5, 0, "Gadget", "h"),
        (18, 1, 999, 5, 1, "Lost", "i"), (20, 2, None, 4, 0, "red", "j"), (21, 1, 1, 20, 0, None, "k"), (22, 2, None, 4, 1, "quick", "l"), (23, 1, 1, 22, 0, None, "m"),
        # Two folders that are each in the other, which nobody comes to.
        (30, 2, None, 31, 0, "Round", "n"), (31, 2, None, 30, 0, "and round", "o"),
    ]
    for i, kind, fk, parent, position, title, guid in marks:
        db.execute("INSERT INTO moz_bookmarks(id,type,fk,parent,position,title,dateAdded,guid) VALUES (?,?,?,?,?,?,?,?)", (i, kind, fk, parent, position, title, t(i), guid))
    db.execute("INSERT INTO moz_keywords(keyword,place_id,post_data) VALUES ('Find',5,NULL),('form',7,'a=%s')")
    db.execute("COMMIT")
    db.close()


def safari(name):
    db = fresh(name, "page_size=1024")
    t = lambda ago: AT - ago - 978_307_200 + 0.75
    db.execute("BEGIN")
    db.execute("CREATE TABLE history_items (id INTEGER PRIMARY KEY AUTOINCREMENT,url TEXT NOT NULL UNIQUE,domain_expansion TEXT NULL,visit_count INTEGER NOT NULL,daily_visit_counts BLOB NOT NULL,weekly_visit_counts BLOB NULL,autocomplete_triggers BLOB NULL,should_recompute_derived_visit_counts INTEGER NOT NULL,visit_count_score INTEGER NOT NULL)")
    db.execute("CREATE TABLE history_visits (id INTEGER PRIMARY KEY AUTOINCREMENT,history_item INTEGER NOT NULL REFERENCES history_items(id) ON DELETE CASCADE,visit_time REAL NOT NULL,title TEXT NULL,load_successful BOOLEAN NOT NULL DEFAULT 1,http_non_get BOOLEAN NOT NULL DEFAULT 0,synthesized BOOLEAN NOT NULL DEFAULT 0,redirect_source INTEGER NULL UNIQUE REFERENCES history_visits(id) ON DELETE CASCADE,redirect_destination INTEGER NULL UNIQUE REFERENCES history_visits(id) ON DELETE CASCADE,origin INTEGER NOT NULL DEFAULT 0,generation INTEGER NOT NULL DEFAULT 0,attributes INTEGER NOT NULL DEFAULT 0,score INTEGER NOT NULL DEFAULT 0)")
    for i, url in enumerate(["https://apple.example/", "https://pear.example/", "https://gone.example/", "http://apple.example/"], 1):
        db.execute("INSERT INTO history_items(id,url,visit_count,daily_visit_counts,should_recompute_derived_visit_counts,visit_count_score) VALUES (?,?,1,x'00',0,1)", (i, url))
    for item, ago, title, good, made, to in [(1, 50, "New name", 1, 0, None), (1, 100, "Old name", 1, 0, None), (2, 40, None, 1, 0, None), (3, 30, "Failed", 0, 0, None), (2, 20, "Made up", 1, 1, None), (4, 51, "", 1, 0, 1)]:
        db.execute("INSERT INTO history_visits(history_item,visit_time,title,load_successful,synthesized,redirect_destination) VALUES (?,?,?,?,?,?)", (item, t(ago), title, good, made, to))
    db.execute("COMMIT")
    db.close()


kinds("kinds.db", "UTF-8")
kinds("kinds16.db", "UTF-16le")
log("log.db")
chrome("chrome.db")
firefox("firefox.db")
safari("safari.db")
