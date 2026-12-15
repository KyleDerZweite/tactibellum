// One entry per file digest. Resolve writes only after the transaction commits.
function transaction(mode, start) {
    return new Promise((resolve, reject) => {
        const open = indexedDB.open("tactibellum-replays", 1);
        open.onupgradeneeded = () => open.result.createObjectStore("files");
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
            const db = open.result;
            try {
                const tx = db.transaction("files", mode);
                tx.oncomplete = () => resolve();
                tx.onabort = () => reject(tx.error);
                start(tx.objectStore("files"));
            } catch (error) {
                reject(error);
            } finally {
                db.close();
            }
        };
    });
}

export function saveReplay(key, file) {
    return transaction("readwrite", store => store.put(file, key));
}

export function restoreReplays(visit) {
    return transaction("readonly", store => {
        const request = store.openCursor();
        request.onsuccess = () => {
            const cursor = request.result;
            if (cursor) {
                visit(cursor.key, cursor.value);
                cursor.continue();
            }
        };
    });
}
