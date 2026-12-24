"""Run after `cargo build --release -p papyrus`. No network, reader, or personal library.

Measures forced headless frames, not GPU presentation or interactive scroll latency.
The wall time includes process startup, loading the library, drawing and saving a PNG.
"""

import os
import re
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def run(binary, folder, count, scene):
    start = time.perf_counter()
    result = subprocess.run(
        [binary, '--scene', scene, '--size', '1200x780', '--frames', '10',
         '--snap', folder / 'frame.png'],
        env=dict(os.environ, PAPYRUS_HOME=str(folder / 'lib'),
                 PAPYRUS_CONFIG=str(folder / 'config.json')),
        capture_output=True, text=True, check=True,
    )
    if not count:
        return
    log = result.stderr + result.stdout
    stats = re.search(r'first frame ([\d.]+) ms, frame cpu .*?p50 ([\d.]+)', log)
    nodes = re.search(r'layout nodes (\d+)', log)
    if not stats or not nodes:
        raise RuntimeError(log)
    print(count, scene, *stats.groups(), nodes[1], round(1000 * (time.perf_counter() - start)), flush=True)


def benchmark(binary):
    with tempfile.TemporaryDirectory(prefix='papyrus-bench-') as tmp:
        folder = Path(tmp)
        run(binary, folder, 0, 'overview')  # Let the app initialize its own schema.
        db = sqlite3.connect(folder / 'lib/.papyrus/library.db')
        print('papers scene first_ms p50_ms layout_nodes wall_ms', flush=True)
        previous = 0
        for count in (100, 1000, 10000):
            with db:
                db.executemany('''
                    INSERT INTO papers (key, title, authors, year, status, summary, added_at, updated_at)
                    VALUES (?, ?, '["Jane Doe", "Sam Lee"]', 2025, 'ready',
                            '{"tldr":"Larger samples reduced variability in this experiment."}', ?, ?)
                ''', ((f'demo{i}', f'Estimating variability in single-cell RNA sequencing study {i}', i, i)
                      for i in range(previous + 1, count + 1)))
                db.execute('INSERT INTO links (src, dst, relation) SELECT id, id-1, \'extends\' FROM papers WHERE id > ?', (max(previous, 1),))
            for scene in ('overview', 'palette'):
                run(binary, folder, count, scene)
            previous = count
        db.close()


if __name__ == '__main__':
    benchmark(sys.argv[1] if len(sys.argv) > 1 else 'target/release/papyrus')
