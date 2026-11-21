/* @ts-self-types="./pin_core.d.ts" */

export class IntoUnderlyingByteSource {
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        IntoUnderlyingByteSourceFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_intounderlyingbytesource_free(ptr, 0);
    }
    /**
     * @returns {number}
     */
    get autoAllocateChunkSize() {
        const ret = wasm.intounderlyingbytesource_autoAllocateChunkSize(this.__wbg_ptr);
        return ret >>> 0;
    }
    cancel() {
        const ptr = this.__destroy_into_raw();
        wasm.intounderlyingbytesource_cancel(ptr);
    }
    /**
     * @param {ReadableByteStreamController} controller
     * @returns {Promise<any>}
     */
    pull(controller) {
        const ret = wasm.intounderlyingbytesource_pull(this.__wbg_ptr, controller);
        return ret;
    }
    /**
     * @param {ReadableByteStreamController} controller
     */
    start(controller) {
        wasm.intounderlyingbytesource_start(this.__wbg_ptr, controller);
    }
    /**
     * @returns {ReadableStreamType}
     */
    get type() {
        const ret = wasm.intounderlyingbytesource_type(this.__wbg_ptr);
        return __wbindgen_enum_ReadableStreamType[ret];
    }
}
if (Symbol.dispose) IntoUnderlyingByteSource.prototype[Symbol.dispose] = IntoUnderlyingByteSource.prototype.free;

export class IntoUnderlyingSink {
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        IntoUnderlyingSinkFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_intounderlyingsink_free(ptr, 0);
    }
    /**
     * @param {any} reason
     * @returns {Promise<any>}
     */
    abort(reason) {
        const ptr = this.__destroy_into_raw();
        const ret = wasm.intounderlyingsink_abort(ptr, reason);
        return ret;
    }
    /**
     * @returns {Promise<any>}
     */
    close() {
        const ptr = this.__destroy_into_raw();
        const ret = wasm.intounderlyingsink_close(ptr);
        return ret;
    }
    /**
     * @param {any} chunk
     * @returns {Promise<any>}
     */
    write(chunk) {
        const ret = wasm.intounderlyingsink_write(this.__wbg_ptr, chunk);
        return ret;
    }
}
if (Symbol.dispose) IntoUnderlyingSink.prototype[Symbol.dispose] = IntoUnderlyingSink.prototype.free;

export class IntoUnderlyingSource {
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        IntoUnderlyingSourceFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_intounderlyingsource_free(ptr, 0);
    }
    cancel() {
        const ptr = this.__destroy_into_raw();
        wasm.intounderlyingsource_cancel(ptr);
    }
    /**
     * @param {ReadableStreamDefaultController} controller
     * @returns {Promise<any>}
     */
    pull(controller) {
        const ret = wasm.intounderlyingsource_pull(this.__wbg_ptr, controller);
        return ret;
    }
}
if (Symbol.dispose) IntoUnderlyingSource.prototype[Symbol.dispose] = IntoUnderlyingSource.prototype.free;

/**
 * Give up on an upload: what it made is deleted, now or when it lands.
 * @param {string} upload_id
 * @returns {Promise<void>}
 */
export function abandon_upload(upload_id) {
    const ptr0 = passStringToWasm0(upload_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.abandon_upload(ptr0, len0);
    return ret;
}

/**
 * Approve a standing request to read one of this identity's private channels, seating its
 * asker. Answers with the seating as JSON.
 * @param {string} app_key_hex
 * @param {Uint8Array} channel_key
 * @param {string} did
 * @param {string} now_iso
 * @returns {Promise<string>}
 */
export function access_approve(app_key_hex, channel_key, did, now_iso) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.access_approve(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    return ret;
}

/**
 * Deny a standing request to read one of this identity's private channels.
 * @param {string} app_key_hex
 * @param {string} channel_id
 * @param {string} did
 * @returns {Promise<void>}
 */
export function access_deny(app_key_hex, channel_id, did) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.access_deny(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * Ask to read a private channel, or withdraw the request, as this identity — answering
 * with the signed request as JSON. The Curator's deliver loop knocks it to `author`.
 * @param {string} app_key_hex
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {boolean} withdrawn
 * @param {string} now_iso
 * @returns {Promise<string>}
 */
export function access_request(app_key_hex, channel_key, author, withdrawn, now_iso) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.access_request(ptr0, len0, ptr1, len1, ptr2, len2, withdrawn, ptr3, len3);
    return ret;
}

/**
 * The collections Activity is derived from, as a JSON array — what a page watches to
 * know when to read itself again. From Rust so the list cannot drift from what
 * `activity_page` reads.
 * @returns {string}
 */
export function activity_collections() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.activity_collections();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Mark what a page of Activity showed as seen. `items_json` is that page's items, as
 * `activity_page` gave them. Answers how many per-instance marks moved.
 * @param {string} items_json
 * @returns {Promise<number>}
 */
export function activity_mark_shown(items_json) {
    const ptr0 = passStringToWasm0(items_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.activity_mark_shown(ptr0, len0);
    return ret;
}

/**
 * One page of this identity's Activity, newest first, as JSON (`ActivityPage`): the items
 * from `offset`, at most `limit` of them, and the total and unread counts across the whole
 * list. A `limit` of zero answers the counts alone.
 * @param {string} app_key_hex
 * @param {number} offset
 * @param {number} limit
 * @returns {Promise<string>}
 */
export function activity_page(app_key_hex, offset, limit) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.activity_page(ptr0, len0, offset, limit);
    return ret;
}

/**
 * A command planned over records handed in — `pin_curator::api::plan_over`, for the
 * integration tier's map, which has no doc. `entries_json` is `[{collection, rkey, value}]`;
 * `device` and `staged` are what its stand-in staging store holds, `pending_json` the
 * pending record a cancel names, and `uploaded_json` its finished uploads as
 * `{uploadID: [attachment]}`.
 * @param {string} app_key_hex
 * @param {string} request
 * @param {string} entries_json
 * @param {boolean} restored
 * @param {string | null | undefined} device
 * @param {string[]} staged
 * @param {string | null | undefined} pending_json
 * @param {string | null | undefined} uploaded_json
 * @param {string} now
 * @returns {string}
 */
export function api_plan_over(app_key_hex, request, entries_json, restored, device, staged, pending_json, uploaded_json, now) {
    let deferred10_0;
    let deferred10_1;
    try {
        const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(entries_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        var ptr3 = isLikeNone(device) ? 0 : passStringToWasm0(device, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len3 = WASM_VECTOR_LEN;
        const ptr4 = passArrayJsValueToWasm0(staged, wasm.__wbindgen_malloc);
        const len4 = WASM_VECTOR_LEN;
        var ptr5 = isLikeNone(pending_json) ? 0 : passStringToWasm0(pending_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len5 = WASM_VECTOR_LEN;
        var ptr6 = isLikeNone(uploaded_json) ? 0 : passStringToWasm0(uploaded_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len6 = WASM_VECTOR_LEN;
        const ptr7 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len7 = WASM_VECTOR_LEN;
        const ret = wasm.api_plan_over(ptr0, len0, ptr1, len1, ptr2, len2, restored, ptr3, len3, ptr4, len4, ptr5, len5, ptr6, len6, ptr7, len7);
        var ptr9 = ret[0];
        var len9 = ret[1];
        if (ret[3]) {
            ptr9 = 0; len9 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred10_0 = ptr9;
        deferred10_1 = len9;
        return getStringFromWasm0(ptr9, len9);
    } finally {
        wasm.__wbindgen_free(deferred10_0, deferred10_1, 1);
    }
}

/**
 * A read answered over records handed in — `pin_curator::api::read_over`.
 * @param {string} app_key_hex
 * @param {string} request
 * @param {string} entries_json
 * @param {boolean} restored
 * @returns {string}
 */
export function api_read_over(app_key_hex, request, entries_json, restored) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(entries_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.api_read_over(ptr0, len0, ptr1, len1, ptr2, len2, restored);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Ask the deliver, identity and engagement loops to run now — after an own act's record was
 * deleted some way other than through its command, as the web's withdrawal ledger retries
 * one.
 */
export function ask_after_own_act() {
    const ret = wasm.ask_after_own_act();
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

/**
 * Who follows a private channel, read from its published tallies and checked: the
 * follower list a member is shown, and what in it did not hold up. JSON, or `undefined`
 * when no tallies are published.
 *
 * `viewer` is this identity's did when it follows the channel, so it expects to be listed.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string | null} [app_key_hex]
 * @param {string | null} [viewer]
 * @returns {Promise<string | undefined>}
 */
export function channel_audit_followers(channel_key, author, app_key_hex, viewer) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    var ptr2 = isLikeNone(app_key_hex) ? 0 : passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(viewer) ? 0 : passStringToWasm0(viewer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    const ret = wasm.channel_audit_followers(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    return ret;
}

/**
 * The checks `channel_audit_followers` makes, over tallies already opened and the count
 * already read from their head. Pure: for the integration tier, whose fakes hold no
 * member's key to open a body with.
 * @param {string} channel_id
 * @param {number | null | undefined} head
 * @param {string} tallies_json
 * @param {string | null} [viewer]
 * @returns {string}
 */
export function channel_check_followers(channel_id, head, tallies_json, viewer) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(tallies_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        var ptr2 = isLikeNone(viewer) ? 0 : passStringToWasm0(viewer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len2 = WASM_VECTOR_LEN;
        const ret = wasm.channel_check_followers(ptr0, len0, isLikeNone(head) ? Number.MAX_SAFE_INTEGER : (head) >>> 0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Commit an owned channel's manifest through the Curator: seal it as its author, upload
 * it, point the locator at it, record the publish state and the blob, reclaim the
 * generation two back, and ask delivery. Returns `Published` as JSON.
 * @param {string} app_key_hex
 * @param {Uint8Array} channel_key
 * @param {string} manifest_json
 * @returns {Promise<string>}
 */
export function channel_commit(app_key_hex, channel_key, manifest_json) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.channel_commit(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * What a deleted channel's manifest locator names, for the int tier's fake locator.
 * @returns {string}
 */
export function channel_deleted_pointer() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.channel_deleted_pointer();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The namespace ids of every channel doc currently open. Lets the app avoid
 * re-importing one it already holds, and gives the Curate page something to show.
 * @returns {any}
 */
export function channel_doc_namespaces() {
    const ret = wasm.channel_doc_namespaces();
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Download and open a channel's conversations at a URL already resolved for it.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string} item_url
 * @param {string | null} [app_key_hex]
 * @returns {Promise<string>}
 */
export function channel_fetch_conversations(channel_key, author, item_url, app_key_hex) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(item_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(app_key_hex) ? 0 : passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    const ret = wasm.channel_fetch_conversations(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    return ret;
}

/**
 * A channel's follower count from the head of its tallies at a URL already resolved for
 * it, or `undefined` when they carry none — every channel's but a private one's.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string} item_url
 * @returns {Promise<number | undefined>}
 */
export function channel_fetch_follower_count(channel_key, author, item_url) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(item_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.channel_fetch_follower_count(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * Download and open a channel's tallies at a URL already resolved for it. Returns the
 * subject-to-tally map as JSON.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string} item_url
 * @param {string | null} [app_key_hex]
 * @returns {Promise<string>}
 */
export function channel_fetch_tallies(channel_key, author, item_url, app_key_hex) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(item_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(app_key_hex) ? 0 : passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    const ret = wasm.channel_fetch_tallies(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    return ret;
}

/**
 * A channel's public identifier, derived from its key. Pin's own format (a truncated
 * SHA-256 in a specific base32 alphabet), so it is derived in one place rather than
 * independently on each side — two sides disagreeing would name the same channel
 * differently and never find each other's.
 * @param {Uint8Array} channel_key
 * @returns {string}
 */
export function channel_id(channel_key) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.channel_id(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Point a deleted channel's manifest locator at `pin_channel::DELETED_POINTER`, keeping the
 * marker for this identity's instances to answer with (`pin_curator::mark_own_deleted`).
 * @param {Uint8Array} channel_key
 * @returns {Promise<void>}
 */
export function channel_mark_deleted(channel_key) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.channel_mark_deleted(ptr0, len0);
    return ret;
}

/**
 * Open a sealed object of a given kind with K. The integration tier's fakes read the
 * channel's counts and words through this, so they check kind as the real fetches do.
 * @param {Uint8Array} channel_key
 * @param {string} kind
 * @param {string} author
 * @param {string} blob
 * @returns {string}
 */
export function channel_open(channel_key, kind, author, blob) {
    let deferred6_0;
    let deferred6_1;
    try {
        const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passStringToWasm0(blob, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len3 = WASM_VECTOR_LEN;
        const ret = wasm.channel_open(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
        var ptr5 = ret[0];
        var len5 = ret[1];
        if (ret[3]) {
            ptr5 = 0; len5 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred6_0 = ptr5;
        deferred6_1 = len5;
        return getStringFromWasm0(ptr5, len5);
    } finally {
        wasm.__wbindgen_free(deferred6_0, deferred6_1, 1);
    }
}

/**
 * Open a sealed manifest blob with K — the path a CACHED copy takes, so that a cached
 * read and a fresh resolve decode identically, with what this tab holds for a manifest
 * whose head carries no read key.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string} blob
 * @param {string | null} [app_key_hex]
 * @returns {Promise<string>}
 */
export function channel_open_blob(channel_key, author, blob, app_key_hex) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(blob, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(app_key_hex) ? 0 : passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    const ret = wasm.channel_open_blob(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    return ret;
}

/**
 * A tallies blob's follower count, from its head alone, or `undefined` when it carries
 * none. Pure: for a blob already in hand.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string} blob
 * @returns {number | undefined}
 */
export function channel_open_follower_count(channel_key, author, blob) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(blob, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.channel_open_follower_count(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return ret[0] === Number.MAX_SAFE_INTEGER ? undefined : ret[0];
}

/**
 * The profile a sealed manifest blob shows to somebody holding only K, or `undefined` when
 * its tier keeps the profile under the content key. Pure: for a blob already in hand.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string} blob
 * @returns {string | undefined}
 */
export function channel_open_profile(channel_key, author, blob) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(blob, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.channel_open_profile(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[3]) {
        throw takeFromExternrefTable0(ret[2]);
    }
    let v4;
    if (ret[0] !== 0) {
        v4 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v4;
}

/**
 * `"deleted"`, `"gone"` or `undefined`, for a channel read's error message — see
 * `pin_channel::read_error_kind`.
 * @param {string} message
 * @returns {string | undefined}
 */
export function channel_read_error_kind(message) {
    const ptr0 = passStringToWasm0(message, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.channel_read_error_kind(ptr0, len0);
    let v2;
    if (ret[0] !== 0) {
        v2 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v2;
}

/**
 * The messages a channel read fails with when the channel is deleted and when its object
 * is not held, for the int tier's fake locator to fail the same way.
 * @returns {string[]}
 */
export function channel_read_errors() {
    const ret = wasm.channel_read_errors();
    var v1 = getArrayJsValueFromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 4, 4);
    return v1;
}

/**
 * Re-sign a channel's current pointer to refresh its TTL, without minting a new object.
 * @param {Uint8Array} channel_key
 * @param {string} item_url
 * @returns {Promise<void>}
 */
export function channel_republish_pointer(channel_key, item_url) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(item_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.channel_republish_pointer(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Read a channel from K alone. `undefined` when the locator resolves to nothing, which
 * is ordinary — unpublished, or aged off the DHT.
 *
 * `author` is the channel's did:dht; the manifest must be signed by it. `app_key_hex`
 * opens a manifest with no read key in its head: as its author when this identity wrote
 * it, or with a key climbed to as a member, which the open doc holds.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string | null} [app_key_hex]
 * @returns {Promise<string | undefined>}
 */
export function channel_resolve(channel_key, author, app_key_hex) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    var ptr2 = isLikeNone(app_key_hex) ? 0 : passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len2 = WASM_VECTOR_LEN;
    const ret = wasm.channel_resolve(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * Where a channel's conversations are (`pin_curator::locate_conversations`), as JSON
 * `{"url":…,"held":…}`, or `undefined` when nothing is published and nothing is held.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string | null} [app_key_hex]
 * @returns {Promise<string | undefined>}
 */
export function channel_resolve_conversations_url(channel_key, author, app_key_hex) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    var ptr2 = isLikeNone(app_key_hex) ? 0 : passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len2 = WASM_VECTOR_LEN;
    const ret = wasm.channel_resolve_conversations_url(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * What a channel's page shows to somebody holding only K: its profile JSON, or `undefined`
 * when nothing is published or the channel shows no page to non-members.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @returns {Promise<string | undefined>}
 */
export function channel_resolve_profile(channel_key, author) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.channel_resolve_profile(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Where a channel's tallies are (`pin_curator::locate_tallies`), as JSON `{"url":…,
 * "held":…}`, or `undefined` when nothing is published and nothing is held.
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string | null} [app_key_hex]
 * @returns {Promise<string | undefined>}
 */
export function channel_resolve_tallies_url(channel_key, author, app_key_hex) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    var ptr2 = isLikeNone(app_key_hex) ? 0 : passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len2 = WASM_VECTOR_LEN;
    const ret = wasm.channel_resolve_tallies_url(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * Seal a payload as a channel's author would, with nothing uploaded. The integration
 * tier's fakes publish through this, so what they put in the fake world is the real
 * format rather than a lookalike.
 * @param {string} app_key_hex
 * @param {Uint8Array} channel_key
 * @param {string} kind
 * @param {string} payload_json
 * @returns {string}
 */
export function channel_seal(app_key_hex, channel_key, kind, payload_json) {
    let deferred6_0;
    let deferred6_1;
    try {
        const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passStringToWasm0(payload_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len3 = WASM_VECTOR_LEN;
        const ret = wasm.channel_seal(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
        var ptr5 = ret[0];
        var len5 = ret[1];
        if (ret[3]) {
            ptr5 = 0; len5 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred6_0 = ptr5;
        deferred6_1 = len5;
        return getStringFromWasm0(ptr5, len5);
    } finally {
        wasm.__wbindgen_free(deferred6_0, deferred6_1, 1);
    }
}

/**
 * Seal a channel's tallies as its author would, with `followers` in the head and the body
 * for members only when it is given — a private channel's tallies — and the public way
 * when it is not. For the integration tier's fakes, as `channel_seal` is.
 * @param {string} app_key_hex
 * @param {Uint8Array} channel_key
 * @param {string} payload_json
 * @param {number | null} [followers]
 * @returns {string}
 */
export function channel_seal_tallies(app_key_hex, channel_key, payload_json, followers) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(payload_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.channel_seal_tallies(ptr0, len0, ptr1, len1, ptr2, len2, isLikeNone(followers) ? Number.MAX_SAFE_INTEGER : (followers) >>> 0);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * The sighting a channel visit leaves over the one held, as JSON, or `undefined` when it
 * would say nothing new. `manifest_json` when the visit read the channel, with
 * `conversations_json` when its conversations read too, each with the URL it was read from,
 * and `tallies_url` when its counts read; `profile_json` when only its profile could be;
 * `fresh` when the pointer named what was read now. For the integration tier's fake visit,
 * which does the reading and leaves the rule to Rust.
 * @param {string | null | undefined} held_json
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @param {string} own_did
 * @param {string | null | undefined} manifest_json
 * @param {string | null | undefined} manifest_url
 * @param {string | null | undefined} conversations_json
 * @param {string | null | undefined} conversations_url
 * @param {string | null | undefined} tallies_url
 * @param {string | null | undefined} profile_json
 * @param {string} now_iso
 * @param {boolean} fresh
 * @returns {string | undefined}
 */
export function channel_sighting_after(held_json, channel_key, author, own_did, manifest_json, manifest_url, conversations_json, conversations_url, tallies_url, profile_json, now_iso, fresh) {
    var ptr0 = isLikeNone(held_json) ? 0 : passStringToWasm0(held_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len0 = WASM_VECTOR_LEN;
    const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(own_did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    var ptr4 = isLikeNone(manifest_json) ? 0 : passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len4 = WASM_VECTOR_LEN;
    var ptr5 = isLikeNone(manifest_url) ? 0 : passStringToWasm0(manifest_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len5 = WASM_VECTOR_LEN;
    var ptr6 = isLikeNone(conversations_json) ? 0 : passStringToWasm0(conversations_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len6 = WASM_VECTOR_LEN;
    var ptr7 = isLikeNone(conversations_url) ? 0 : passStringToWasm0(conversations_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len7 = WASM_VECTOR_LEN;
    var ptr8 = isLikeNone(tallies_url) ? 0 : passStringToWasm0(tallies_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len8 = WASM_VECTOR_LEN;
    var ptr9 = isLikeNone(profile_json) ? 0 : passStringToWasm0(profile_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len9 = WASM_VECTOR_LEN;
    const ptr10 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len10 = WASM_VECTOR_LEN;
    const ret = wasm.channel_sighting_after(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, ptr4, len4, ptr5, len5, ptr6, len6, ptr7, len7, ptr8, len8, ptr9, len9, ptr10, len10, fresh);
    if (ret[3]) {
        throw takeFromExternrefTable0(ret[2]);
    }
    let v12;
    if (ret[0] !== 0) {
        v12 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v12;
}

/**
 * What a channel visit read that opened nothing comes to (`pin_curator::sightings::visit_miss`),
 * as JSON `{"gone": why | null, "sighting": … | null}`: why it is gone, if it is, as
 * `pin_curator::gone::Why` serializes, and the sighting it leaves over `held_json` when that
 * moved. `pointer` is `deleted`, `current`, `absent` or `unknown`; `directory` is `lists`,
 * `omits` or `notRead`. For the integration tier's fake visit, which does the reading and
 * leaves the rule to Rust.
 * @param {string | null | undefined} held_json
 * @param {string} pointer
 * @param {string} directory
 * @param {boolean} object_missing
 * @param {string} now_iso
 * @returns {string}
 */
export function channel_visit_miss(held_json, pointer, directory, object_missing, now_iso) {
    let deferred6_0;
    let deferred6_1;
    try {
        var ptr0 = isLikeNone(held_json) ? 0 : passStringToWasm0(held_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(pointer, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(directory, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len3 = WASM_VECTOR_LEN;
        const ret = wasm.channel_visit_miss(ptr0, len0, ptr1, len1, ptr2, len2, object_missing, ptr3, len3);
        var ptr5 = ret[0];
        var len5 = ret[1];
        if (ret[3]) {
            ptr5 = 0; len5 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred6_0 = ptr5;
        deferred6_1 = len5;
        return getStringFromWasm0(ptr5, len5);
    } finally {
        wasm.__wbindgen_free(deferred6_0, deferred6_1, 1);
    }
}

/**
 * The collection holding the comments this identity has written.
 * @returns {string}
 */
export function comment_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.comment_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Write a comment the frontend drafted — its marks and its record — and ask delivery and
 * the directory to run now. Answers its id.
 * @param {string} app_key_hex
 * @param {string} draft_json
 * @param {string} now
 * @returns {Promise<string>}
 */
export function comment_command(app_key_hex, draft_json, now) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(draft_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.comment_command(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * The collection naming the Sia objects a comment's files were uploaded as.
 *
 * Written here, swept by the Curator: the composer is where the bytes go up and so is the
 * only place that learns the object ids, and reclaiming them is credential-bound work that
 * belongs with the rest of the Curator's housekeeping.
 * @returns {string}
 */
export function comment_files_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.comment_files_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * What writing a comment writes, in order, and its id, as JSON —
 * `{commentID, writes: [{collection, rkey, value}]}` with each value the exact text to
 * store. The command's own plan apart from any doc, for the integration tier's map.
 * @param {string} app_key_hex
 * @param {string} draft_json
 * @param {string} now
 * @returns {string}
 */
export function comment_plan(app_key_hex, draft_json, now) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(draft_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.comment_plan(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Where one of this identity's own comments lives, by the subject it is about and its own
 * id.
 * @param {string} subject
 * @param {string} comment_id
 * @returns {string}
 */
export function comment_rkey(subject, comment_id) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(subject, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(comment_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.comment_rkey(ptr0, len0, ptr1, len1);
        deferred3_0 = ret[0];
        deferred3_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * The collection saying which of this identity's comments get published sealed.
 *
 * Written here and read by the publish loop, which is why the name comes from Rust: the
 * composer knows the subject channel's visibility and the loop knows how to seal, and a
 * collection spelled twice would have one side marking where the other never looks.
 * @returns {string}
 */
export function comment_seal_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.comment_seal_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * A comment's own identity: a hash over who wrote it and when.
 *
 * Derived from the record rather than from where a host publishes it, so nobody can
 * reassign it and orphan the engagement on it. Exposed because the frontend addresses a
 * comment it just wrote and has to reach the same address the Curator will.
 * @param {string} actor
 * @param {string} created_at
 * @returns {string}
 */
export function comment_subject(actor, created_at) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(actor, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(created_at, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.comment_subject(ptr0, len0, ptr1, len1);
        deferred3_0 = ret[0];
        deferred3_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * What taking a comment back deletes, in order, as JSON `[{collection, rkey}]`.
 * @param {string} item_json
 * @param {string} comment_id
 * @returns {string}
 */
export function comment_withdrawal_plan(item_json, comment_id) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(comment_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.comment_withdrawal_plan(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Choose the relays before anything that reaches the network is built.
 *
 * Sets `pin_pkarr`'s fan-out as a side effect, so the two legs cannot be configured
 * out of step with one another.
 * @param {string[]} pkarr
 * @param {string[]} iroh
 */
export function configure_relays(pkarr, iroh) {
    const ptr0 = passArrayJsValueToWasm0(pkarr, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArrayJsValueToWasm0(iroh, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.configure_relays(ptr0, len0, ptr1, len1);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

/**
 * A plaintext content fingerprint (CIDv1, raw codec, SHA-256).
 *
 * Uploads already carry their own hash back from `pin-sia`, so nothing in the
 * production path calls this — it exists for bytes the app holds without having just
 * uploaded them, which today means the integration tier's fake client.
 * @param {Uint8Array} bytes
 * @returns {string}
 */
export function content_hash(bytes) {
    let deferred2_0;
    let deferred2_1;
    try {
        const ptr0 = passArray8ToWasm0(bytes, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.content_hash(ptr0, len0);
        deferred2_0 = ret[0];
        deferred2_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
    }
}

/**
 * The collection the content keys this identity climbed to live in, one per channel and
 * epoch. A write here is a members-only channel becoming readable.
 * @returns {string}
 */
export function content_key_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.content_key_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Run a command from the Curator's API (`pin_curator::api`). The answer is the API's JSON,
 * errors included; this rejects only when there is no engine to ask.
 * @param {string} request
 * @returns {Promise<string>}
 */
export function curator_call(request) {
    const ptr0 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.curator_call(ptr0, len0);
    return ret;
}

/**
 * Answer a read from the Curator's API.
 * @param {string} request
 * @returns {Promise<string>}
 */
export function curator_read(request) {
    const ptr0 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.curator_read(ptr0, len0);
    return ret;
}

/**
 * The collections a read depends on, so the client can read again when one changes.
 * @param {string} request
 * @returns {string[]}
 */
export function curator_read_collections(request) {
    const ptr0 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.curator_read_collections(ptr0, len0);
    if (ret[3]) {
        throw takeFromExternrefTable0(ret[2]);
    }
    var v2 = getArrayJsValueFromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 4, 4);
    return v2;
}

/**
 * Open a base64 blob sealed under a channel key. The plaintext is UTF-8 (a manifest's
 * JSON), so this returns it as a string.
 * @param {Uint8Array} key
 * @param {string} blob_b64
 * @returns {string}
 */
export function decrypt_for_channel(key, blob_b64) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passArray8ToWasm0(key, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(blob_b64, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.decrypt_for_channel(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Delete a record from a channel doc (author side).
 * @param {string} ns_id
 * @param {string} collection
 * @param {string} rkey
 * @returns {Promise<void>}
 */
export function delete_channel_record(ns_id, collection, rkey) {
    const ptr0 = passStringToWasm0(ns_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(collection, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(rkey, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.delete_channel_record(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * Delete a record (tombstone).
 * @param {string} collection
 * @param {string} rkey
 * @returns {Promise<void>}
 */
export function delete_record(collection, rkey) {
    const ptr0 = passStringToWasm0(collection, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(rkey, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.delete_record(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * A channel's iroh-docs namespace seed (AppKey-derived — the write capability stays
 * with the author).
 * @param {Uint8Array} app_key
 * @param {string} channel_id
 * @returns {Uint8Array}
 */
export function derive_channel_doc_seed(app_key, channel_id) {
    const ptr0 = passArray8ToWasm0(app_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.derive_channel_doc_seed(ptr0, len0, ptr1, len1);
    var v3 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v3;
}

/**
 * The pkarr seed for a channel's read-DocTicket record, from its content key C.
 * @param {Uint8Array} content_key
 * @returns {Uint8Array}
 */
export function derive_channel_doc_ticket_seed(content_key) {
    const ptr0 = passArray8ToWasm0(content_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_channel_doc_ticket_seed(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * A channel's pkarr locator seed, from its channel key K.
 * @param {Uint8Array} channel_key
 * @returns {Uint8Array}
 */
export function derive_channel_locator_seed(channel_key) {
    const ptr0 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_channel_locator_seed(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * The identity's did:dht ed25519 seed — the same value `identity.rs` derives.
 * @param {Uint8Array} app_key
 * @returns {Uint8Array}
 */
export function derive_did_dht_seed(app_key) {
    const ptr0 = passArray8ToWasm0(app_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_did_dht_seed(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * Pin-record encryption key.
 * @param {Uint8Array} app_key
 * @returns {Uint8Array}
 */
export function derive_pinned_key(app_key) {
    const ptr0 = passArray8ToWasm0(app_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_pinned_key(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * Publish-state encryption key.
 * @param {Uint8Array} app_key
 * @returns {Uint8Array}
 */
export function derive_published_key(app_key) {
    const ptr0 = passArray8ToWasm0(app_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_published_key(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * The pkarr seed for one instance's rendezvous entry.
 * @param {Uint8Array} rendezvous_seed
 * @param {string} instance_id
 * @returns {Uint8Array}
 */
export function derive_rendezvous_instance_seed(rendezvous_seed, instance_id) {
    const ptr0 = passArray8ToWasm0(rendezvous_seed, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(instance_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.derive_rendezvous_instance_seed(ptr0, len0, ptr1, len1);
    var v3 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v3;
}

/**
 * The pkarr seed for your instance-rendezvous directory.
 * @param {Uint8Array} app_key
 * @returns {Uint8Array}
 */
export function derive_rendezvous_seed(app_key) {
    const ptr0 = passArray8ToWasm0(app_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_rendezvous_seed(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * The pkarr seed for your settings-snapshot pointer.
 * @param {Uint8Array} app_key
 * @returns {Uint8Array}
 */
export function derive_settings_locator_seed(app_key) {
    const ptr0 = passArray8ToWasm0(app_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_settings_locator_seed(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * Sia whole-doc snapshot encryption key.
 * @param {Uint8Array} app_key
 * @returns {Uint8Array}
 */
export function derive_snapshot_key(app_key) {
    const ptr0 = passArray8ToWasm0(app_key, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.derive_snapshot_key(ptr0, len0);
    var v2 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
    wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    return v2;
}

/**
 * The collection holding what this identity knows about other identities — their
 * profile, where to reach them, the channels they advertise and who they point at.
 *
 * The rkey is the other identity's `did:dht` verbatim, so there is no builder to spell
 * twice. The collection name still comes from Rust for the reason `tally_rkey` does: the
 * crawl writes these records and the frontend reads them, and an address spelled twice
 * would have one side writing where the other never looks.
 * @returns {string}
 */
export function directory_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.directory_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The record a visit makes of somebody from their packet and the directory blob it names,
 * as JSON, or `undefined` when the packet names no directory. For the integration tier's
 * fake visit, which does the reading and leaves the rule to Rust.
 * @param {string} records_json
 * @param {string} blob_json
 * @param {string} now_iso
 * @returns {string | undefined}
 */
export function directory_record_from(records_json, blob_json, now_iso) {
    const ptr0 = passStringToWasm0(records_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(blob_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.directory_record_from(ptr0, len0, ptr1, len1, ptr2, len2);
    if (ret[3]) {
        throw takeFromExternrefTable0(ret[2]);
    }
    let v4;
    if (ret[0] !== 0) {
        v4 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v4;
}

/**
 * Who the crawl should read next, in order.
 *
 * Exported so the decision can be exercised over whole synthetic graphs rather than only
 * over hand-built cases: the frontier grows as records are recorded, so the questions
 * worth answering about it — does coverage converge, how many passes does a budget need,
 * does anybody starve — are about many passes rather than one call. This is the REAL
 * function the loop runs, not a copy of its rules in another language, which is the only
 * way the answers say anything about what ships.
 *
 * `held` is `{did: [dids they point at]}` — the edges alone, since that is all the order
 * depends on. `r0` is this identity's own graph, excluded from the result because the
 * engagement crawl reads exactly that set already. `first_json` is who is read ahead of it.
 * @param {string} r0_json
 * @param {string} held_json
 * @param {string} first_json
 * @returns {string}
 */
export function discovery_frontier(r0_json, held_json, first_json) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(r0_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(held_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(first_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.discovery_frontier(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Seal a UTF-8 string under a channel key, returning the base64 blob.
 * @param {Uint8Array} key
 * @param {string} plaintext
 * @returns {string}
 */
export function encrypt_for_channel(key, plaintext) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passArray8ToWasm0(key, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(plaintext, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.encrypt_for_channel(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * The collection this identity's own endorsements live in.
 * @returns {string}
 */
export function endorse_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.endorse_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Where one endorsement of a COMMENT lives.
 *
 * Its own entry point because a comment's subject comes from a different derivation: a
 * post's is over `(channelID, publishedAt)`, a comment's is over `(actor, createdAt)`. The
 * kind and the keyspace are identical, so only the subject differs.
 * @param {string} kind
 * @param {string} actor
 * @param {string} created_at
 * @returns {string}
 */
export function endorse_comment_rkey(kind, actor, created_at) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(actor, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(created_at, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.endorse_comment_rkey(ptr0, len0, ptr1, len1, ptr2, len2);
        deferred4_0 = ret[0];
        deferred4_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Make a gesture — like, pin, repost — on the item the frontend names, and ask delivery
 * and the directory to run now. Answers whether a record was written.
 * @param {string} app_key_hex
 * @param {string} kind
 * @param {string} item_json
 * @param {string | null | undefined} reference
 * @param {string} now
 * @returns {Promise<boolean>}
 */
export function endorse_gesture(app_key_hex, kind, item_json, reference, now) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(reference) ? 0 : passStringToWasm0(reference, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    const ptr4 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len4 = WASM_VECTOR_LEN;
    const ret = wasm.endorse_gesture(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, ptr4, len4);
    return ret;
}

/**
 * Where one endorsement lives. Needed on its own as well as from `sign_endorsement`,
 * because withdrawing one addresses the record without producing another.
 * @param {string} kind
 * @param {string} channel_id
 * @param {string} published_at
 * @param {string | null} [attachment]
 * @returns {string}
 */
export function endorse_rkey(kind, channel_id, published_at, attachment) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(published_at, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        var ptr3 = isLikeNone(attachment) ? 0 : passStringToWasm0(attachment, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len3 = WASM_VECTOR_LEN;
        const ret = wasm.endorse_rkey(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
        deferred5_0 = ret[0];
        deferred5_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Whether an endorsement holds up: signed by the identity it claims, and consistent
 * with any coordinates it carries.
 *
 * Exposed so nothing verifies a record twice. Anything that displays a count from
 * records it did not write is asserting they are real, and a second implementation of
 * that check is a second chance to accept a forgery.
 * @param {string} record_json
 */
export function endorsement_verify(record_json) {
    const ptr0 = passStringToWasm0(record_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.endorsement_verify(ptr0, len0);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

/**
 * The subject an endorsement of this item names — the hash a count is keyed by, so a
 * reader can find the aggregate for something it is displaying.
 *
 * `attachment` names one of the post's attachments by its content hash, in which case
 * the subject is that FILE's rather than the post's. Its count is separate on purpose:
 * keeping an attachment alive is not keeping the post alive, and counting a partial
 * custodian as a full one would overstate the redundancy the number reports.
 * @param {string} channel_id
 * @param {string} published_at
 * @param {string | null} [attachment]
 * @returns {string}
 */
export function engagement_subject(channel_id, published_at, attachment) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(published_at, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        var ptr2 = isLikeNone(attachment) ? 0 : passStringToWasm0(attachment, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len2 = WASM_VECTOR_LEN;
        const ret = wasm.engagement_subject(ptr0, len0, ptr1, len1, ptr2, len2);
        deferred4_0 = ret[0];
        deferred4_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * A private channel's tallies as its author's Curator publishes them: a follow signed by
 * each of `follower_app_keys` (hex), folded, with the set beside the count. For the
 * integration tier, as `channel_seal` is — what it puts in a fake world is the real format.
 * @param {string} author
 * @param {string} channel_id
 * @param {string[]} follower_app_keys
 * @param {string} now
 * @returns {string}
 */
export function fold_channel_follows(author, channel_id, follower_app_keys, now) {
    let deferred6_0;
    let deferred6_1;
    try {
        const ptr0 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passArrayJsValueToWasm0(follower_app_keys, wasm.__wbindgen_malloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len3 = WASM_VECTOR_LEN;
        const ret = wasm.fold_channel_follows(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
        var ptr5 = ret[0];
        var len5 = ret[1];
        if (ret[3]) {
            ptr5 = 0; len5 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred6_0 = ptr5;
        deferred6_1 = len5;
        return getStringFromWasm0(ptr5, len5);
    } finally {
        wasm.__wbindgen_free(deferred6_0, deferred6_1, 1);
    }
}

/**
 * Where this identity's follow of one subject lives — a channelID or a did.
 *
 * From Rust because the Curator is the only writer of these records and the frontend only
 * reads one, to tell whether a published count can have seen it yet; a second spelling of
 * the key would have it looking where nothing is ever written.
 * @param {string} subject
 * @returns {string}
 */
export function follow_rkey(subject) {
    let deferred2_0;
    let deferred2_1;
    try {
        const ptr0 = passStringToWasm0(subject, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.follow_rkey(ptr0, len0);
        deferred2_0 = ret[0];
        deferred2_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
    }
}

/**
 * The record a gesture would write over `held_json`, as the exact JSON to store, or
 * `undefined` when what is held already says the same — `endorse_gesture`'s rules apart
 * from any doc. For the integration tier, whose doc is a map.
 * @param {string} app_key_hex
 * @param {string} kind
 * @param {string} item_json
 * @param {string | null | undefined} reference
 * @param {string | null | undefined} held_json
 * @param {string} now
 * @returns {string | undefined}
 */
export function gesture_record(app_key_hex, kind, item_json, reference, held_json, now) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    var ptr3 = isLikeNone(reference) ? 0 : passStringToWasm0(reference, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len3 = WASM_VECTOR_LEN;
    var ptr4 = isLikeNone(held_json) ? 0 : passStringToWasm0(held_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len4 = WASM_VECTOR_LEN;
    const ptr5 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len5 = WASM_VECTOR_LEN;
    const ret = wasm.gesture_record(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, ptr4, len4, ptr5, len5);
    if (ret[3]) {
        throw takeFromExternrefTable0(ret[2]);
    }
    let v7;
    if (ret[0] !== 0) {
        v7 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v7;
}

/**
 * Where a gesture on the item the frontend names lives in `endorse/`.
 * @param {string} kind
 * @param {string} item_json
 * @returns {string}
 */
export function gesture_rkey(kind, item_json) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.gesture_rkey(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Read a record from a channel doc, or `undefined` if absent.
 *
 * Author-AGNOSTIC (`single_latest_per_key`, no author filter) — deliberately. On the
 * subscriber side the entry was written by the channel owner, whose `AuthorId` we
 * don't hold and would otherwise have to publish. Safe because the capability is
 * read-only for everyone but the owner: any entry at this key IS theirs. This is the
 * simplification the read-ticket choice buys.
 * @param {string} ns_id
 * @param {string} collection
 * @param {string} rkey
 * @returns {Promise<Uint8Array | undefined>}
 */
export function get_channel_record(ns_id, collection, rkey) {
    const ptr0 = passStringToWasm0(ns_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(collection, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(rkey, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.get_channel_record(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * Read a record's bytes, or `undefined` if absent.
 * @param {string} collection
 * @param {string} rkey
 * @returns {Promise<Uint8Array | undefined>}
 */
export function get_record(collection, rkey) {
    const ptr0 = passStringToWasm0(collection, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(rkey, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.get_record(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Subscriber side: import a channel's read ticket and live-sync it. Returns the
 * namespace id. `on_event(nsID, kind, key)` fires per `LiveEvent` — structured
 * rather than one string so the frontend never parses a label, and the desktop's
 * Tauri-event payload carries the same three fields.
 *
 * Uses `import_and_subscribe`, which subscribes BEFORE starting sync — so the first
 * reconciliation's events can't be missed (the initial catch-up is exactly the one
 * we most want to see).
 * @param {string} ticket
 * @param {Function} on_event
 * @returns {Promise<string>}
 */
export function import_channel_doc(ticket, on_event) {
    const ptr0 = passStringToWasm0(ticket, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.import_channel_doc(ptr0, len0, on_event);
    return ret;
}

/**
 * Whether an object's Sia metadata says it is one of this identity's settings
 * snapshots.
 *
 * The Curator writes the tag and the frontend's restore reads it, so this is the
 * reader itself rather than the value it matches on — a field name is as load-bearing
 * as its value, and a second spelling in TypeScript would not error, it would simply
 * stop finding snapshots. See `pin_derive::is_snapshot_tag`.
 * @param {string} metadata
 * @returns {boolean}
 */
export function is_snapshot_tag(metadata) {
    const ptr0 = passStringToWasm0(metadata, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.is_snapshot_tag(ptr0, len0);
    return ret !== 0;
}

/**
 * The collection the author's answers to requests live in.
 * @returns {string}
 */
export function join_decision_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.join_decision_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The collection recording which of this identity's requests were turned down.
 * @returns {string}
 */
export function join_denied_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.join_denied_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The collection the requests to read this identity's private channels live in.
 * @returns {string}
 */
export function join_inbox_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.join_inbox_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The collection this identity's own requests to read private channels live in.
 * @returns {string}
 */
export function join_request_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.join_request_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * `pin_curator::ladder::decide` for the int tier's fake reads: what the pointer answered
 * (`answered` false when nobody did; `pointer_url` the URL it named, absent when none) and
 * the URL held for it, to `{"kind":"url","url","freshness"}`, `{"kind":"deleted"}`,
 * `{"kind":"absent"}` or `{"kind":"unknown"}`.
 * @param {boolean} answered
 * @param {string | null} [pointer_url]
 * @param {string | null} [held]
 * @returns {string}
 */
export function ladder_decide(answered, pointer_url, held) {
    let deferred3_0;
    let deferred3_1;
    try {
        var ptr0 = isLikeNone(pointer_url) ? 0 : passStringToWasm0(pointer_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len0 = WASM_VECTOR_LEN;
        var ptr1 = isLikeNone(held) ? 0 : passStringToWasm0(held, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len1 = WASM_VECTOR_LEN;
        const ret = wasm.ladder_decide(answered, ptr0, len0, ptr1, len1);
        deferred3_0 = ret[0];
        deferred3_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Every record in the doc, as `{collection, rkey}` pairs (JSON). Used to snapshot the
 * whole doc (docsMirror).
 *
 * The key is split HERE, by `pin_derive`'s `RecordKey`, rather than handed over raw
 * for the frontend to split — so this engine and the desktop's decompose keys with
 * one definition. Keys that aren't record keys are skipped: a whole-doc snapshot
 * shouldn't fail over one stray key.
 * @returns {Promise<string>}
 */
export function list_all() {
    const ret = wasm.list_all();
    return ret;
}

/**
 * List the rkeys under a collection (entries whose key starts with `collection/`).
 * Returns a JS array of strings.
 * @param {string} collection
 * @returns {Promise<any>}
 */
export function list_records(collection) {
    const ptr0 = passStringToWasm0(collection, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.list_records(ptr0, len0);
    return ret;
}

/**
 * Read somebody for a screen that is not looking at them — a name, a portal, a follow
 * (`pin_curator::look_up_person`): as `visit_person`, with no sighting.
 * @param {string} app_key_hex
 * @param {string} did
 * @returns {Promise<string>}
 */
export function look_up_person(app_key_hex, did) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.look_up_person(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Circulate somebody else's post in this channel, as a reference to it.
 * @param {string} manifest_json
 * @param {string} repost_json
 * @param {string} now
 * @returns {string}
 */
export function manifest_add_repost(manifest_json, repost_json, now) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(repost_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_add_repost(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Add a newly published item to the front of the channel.
 * @param {string} manifest_json
 * @param {string} item_json
 * @param {string} now
 * @returns {string}
 */
export function manifest_append_item(manifest_json, item_json, now) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_append_item(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Shape an upload result and a draft into the item that goes in the manifest.
 * @param {string} uploaded_json
 * @param {string} draft_json
 * @param {string} now
 * @returns {string}
 */
export function manifest_build_item(uploaded_json, draft_json, now) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(uploaded_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(draft_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_build_item(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Build the manifest a new channel starts life as.
 *
 * Images arrive already stored, as references inside the args — storing bytes needs a
 * connected Sia session, and which one that is differs by platform, so it stays with the
 * caller and this stays a pure build.
 * @param {string} new_channel_json
 * @param {string} now
 * @returns {string}
 */
export function manifest_create_channel(new_channel_json, now) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(new_channel_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_create_channel(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Retract one item, returning the next manifest and the bytes nothing else references.
 * @param {string} manifest_json
 * @param {string} item_id
 * @param {string[]} protected_object_ids
 * @param {string} now
 * @returns {string}
 */
export function manifest_delete_item(manifest_json, item_id, protected_object_ids, now) {
    let deferred6_0;
    let deferred6_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(item_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passArrayJsValueToWasm0(protected_object_ids, wasm.__wbindgen_malloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len3 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_delete_item(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
        var ptr5 = ret[0];
        var len5 = ret[1];
        if (ret[3]) {
            ptr5 = 0; len5 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred6_0 = ptr5;
        deferred6_1 = len5;
        return getStringFromWasm0(ptr5, len5);
    } finally {
        wasm.__wbindgen_free(deferred6_0, deferred6_1, 1);
    }
}

/**
 * Apply a patch to a channel's details, reporting the images it left behind.
 * @param {string} manifest_json
 * @param {string} patch_json
 * @param {string} now
 * @returns {string}
 */
export function manifest_edit_channel(manifest_json, patch_json, now) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(patch_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_edit_channel(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * Replace an item's content, keeping its place in the channel's chronology.
 * @param {string} manifest_json
 * @param {string} old_item_id
 * @param {string} new_item_json
 * @param {string[]} removed_attachment_object_ids
 * @param {string} now
 * @returns {string}
 */
export function manifest_edit_item(manifest_json, old_item_id, new_item_json, removed_attachment_object_ids, now) {
    let deferred7_0;
    let deferred7_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(old_item_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(new_item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passArrayJsValueToWasm0(removed_attachment_object_ids, wasm.__wbindgen_malloc);
        const len3 = WASM_VECTOR_LEN;
        const ptr4 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len4 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_edit_item(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, ptr4, len4);
        var ptr6 = ret[0];
        var len6 = ret[1];
        if (ret[3]) {
            ptr6 = 0; len6 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred7_0 = ptr6;
        deferred7_1 = len6;
        return getStringFromWasm0(ptr6, len6);
    } finally {
        wasm.__wbindgen_free(deferred7_0, deferred7_1, 1);
    }
}

/**
 * Enumerate what a whole-channel retract leaves behind. `manifest_json` is empty when
 * the locator no longer resolves — a retract whose target is already gone still
 * succeeds, having nothing to enumerate.
 * @param {string} manifest_json
 * @param {string[]} protected_object_ids
 * @returns {string}
 */
export function manifest_enumerate_retract(manifest_json, protected_object_ids) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passArrayJsValueToWasm0(protected_object_ids, wasm.__wbindgen_malloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_enumerate_retract(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Retract a single attachment, leaving the post and its other files in place.
 * @param {string} manifest_json
 * @param {string} item_id
 * @param {string} attachment_url
 * @param {string[]} protected_object_ids
 * @param {string} now
 * @returns {string}
 */
export function manifest_remove_attachment(manifest_json, item_id, attachment_url, protected_object_ids, now) {
    let deferred7_0;
    let deferred7_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(item_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(attachment_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ptr3 = passArrayJsValueToWasm0(protected_object_ids, wasm.__wbindgen_malloc);
        const len3 = WASM_VECTOR_LEN;
        const ptr4 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len4 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_remove_attachment(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, ptr4, len4);
        var ptr6 = ret[0];
        var len6 = ret[1];
        if (ret[3]) {
            ptr6 = 0; len6 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred7_0 = ptr6;
        deferred7_1 = len6;
        return getStringFromWasm0(ptr6, len6);
    } finally {
        wasm.__wbindgen_free(deferred7_0, deferred7_1, 1);
    }
}

/**
 * Stop circulating something here. Nothing to reclaim: a portal never held bytes.
 *
 * Takes the whole address as JSON rather than its parts as arguments, because the address
 * now has an optional part — which comment, if it is a comment — and a signature that grows
 * an argument per tier is one every call site has to be revisited for.
 * @param {string} manifest_json
 * @param {string} address_json
 * @param {string} now
 * @returns {string}
 */
export function manifest_remove_repost(manifest_json, address_json, now) {
    let deferred5_0;
    let deferred5_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(address_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(now, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_remove_repost(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * `manifest_json` as the own-manifest commit commits it: `conversations` set from whether the
 * channel's conversations have been published. The commit's own rule, for the integration
 * tier's fake.
 * @param {string} manifest_json
 * @param {boolean} published
 * @returns {string}
 */
export function manifest_stamp_conversations(manifest_json, published) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(manifest_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.manifest_stamp_conversations(ptr0, len0, published);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * How many files a comment may carry. Exposed for the same reason: a composer that let
 * somebody pick a fifth would fail them at the signature, having already uploaded it.
 * @returns {number}
 */
export function max_comment_attachments() {
    const ret = wasm.max_comment_attachments();
    return ret >>> 0;
}

/**
 * The longest body a comment may carry, in bytes. Exposed so a composer can say no before
 * somebody writes past it, rather than failing at the signature.
 * @returns {number}
 */
export function max_comment_bytes() {
    const ret = wasm.max_comment_bytes();
    return ret >>> 0;
}

/**
 * The collection a channel's roster lives in. From Rust so the frontend reads where the
 * Curator writes.
 * @returns {string}
 */
export function members_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.members_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Seat a person in one of this identity's members-only channels and seal their invitation,
 * answering with the seating as JSON. `enc_key_b64` is the encryption key their directory
 * publishes. A person already in is answered with the seating they have.
 * @param {string} app_key_hex
 * @param {Uint8Array} channel_key
 * @param {string} did
 * @param {string} enc_key_b64
 * @param {string} now_iso
 * @returns {Promise<string>}
 */
export function members_invite(app_key_hex, channel_key, did, enc_key_b64, now_iso) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passStringToWasm0(enc_key_b64, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len3 = WASM_VECTOR_LEN;
    const ptr4 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len4 = WASM_VECTOR_LEN;
    const ret = wasm.members_invite(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3, ptr4, len4);
    return ret;
}

/**
 * Take a person out of one of this identity's members-only channels, answering with how
 * many of their seatings were standing.
 * @param {string} channel_id
 * @param {string} did
 * @param {string} now_iso
 * @returns {Promise<number>}
 */
export function members_remove(channel_id, did, now_iso) {
    const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.members_remove(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * The collection this identity's memberships live in.
 * @returns {string}
 */
export function membership_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.membership_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Everyone the mention picker can offer, ranked with the people in `context` first — see
 * `pin_curator::people`. As JSON, a list of `MentionCandidate`.
 * @param {string} app_key_hex
 * @param {string[]} context
 * @returns {Promise<string>}
 */
export function mention_candidates(app_key_hex, context) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArrayJsValueToWasm0(context, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.mention_candidates(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Block `did` as of `at`, with `undo_json` (a `pin_curator::moderation::Undo`) recording
 * what the block took away. Answers whether anything was written: a block already standing
 * keeps the moment and the record it was made with.
 * @param {string} did
 * @param {string} at
 * @param {string} undo_json
 * @returns {Promise<boolean>}
 */
export function moderation_block(did, at, undo_json) {
    const ptr0 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(at, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(undo_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.moderation_block(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * The collections the moderation lists live in, as a JSON array.
 * @returns {string}
 */
export function moderation_collections() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.moderation_collections();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Everything this identity has muted and blocked, as JSON (`Moderation`).
 * @returns {Promise<string>}
 */
export function moderation_read() {
    const ret = wasm.moderation_read();
    return ret;
}

/**
 * Put `id` on the moderation list named `list` (`block`, `mute-person`, `mute-channel`)
 * or take it off, as of `at`. Answers whether anything was written.
 * @param {string} list
 * @param {string} id
 * @param {boolean} on
 * @param {string} at
 * @returns {Promise<boolean>}
 */
export function moderation_set(list, id, on, at) {
    const ptr0 = passStringToWasm0(list, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(at, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.moderation_set(ptr0, len0, ptr1, len1, on, ptr2, len2);
    return ret;
}

/**
 * Open (create) the in-memory doc engine, with the namespace + author derived from
 * the Sia AppKey. Returns the namespace id. A second call rebuilds from scratch.
 *
 * Refuses to bind until `configure_relays` has run. An endpoint built on a compiled-in
 * default would reach the network and work, against relays nobody picked, which is the
 * failure that takes longest to notice.
 * @param {string} app_key_hex
 * @returns {Promise<string>}
 */
export function open(app_key_hex) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.open(ptr0, len0);
    return ret;
}

/**
 * Author side: open (or reopen) the write replica of a channel's doc from its
 * 32-byte namespace seed. Returns the namespace id. Idempotent — opening the same
 * channel twice reuses the replica rather than rebuilding it.
 *
 * The seed is derived by the app (from the AppKey + channelID) and handed in as
 * hex, rather than derived here from an `info` in `pin-derive`: since one
 * implementation computes it for both engines, there are no two copies to drift.
 * @param {string} ns_seed_hex
 * @returns {Promise<string>}
 */
export function open_channel_doc(ns_seed_hex) {
    const ptr0 = passStringToWasm0(ns_seed_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.open_channel_doc(ptr0, len0);
    return ret;
}

/**
 * A pending record marked cancelled — what a `cancel` write does, for the integration
 * tier's map. `None` when the record does not read.
 * @param {string} record
 * @returns {string | undefined}
 */
export function pending_cancelled(record) {
    const ptr0 = passStringToWasm0(record, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.pending_cancelled(ptr0, len0);
    let v2;
    if (ret[0] !== 0) {
        v2 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v2;
}

/**
 * The person sighting a profile visit leaves over the one held, as JSON, or `undefined`
 * when it would say nothing new. For the integration tier's fake visit.
 * @param {string | null | undefined} held_json
 * @param {string} now_iso
 * @returns {string | undefined}
 */
export function person_sighting_after(held_json, now_iso) {
    var ptr0 = isLikeNone(held_json) ? 0 : passStringToWasm0(held_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    var len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(now_iso, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.person_sighting_after(ptr0, len0, ptr1, len1);
    if (ret[3]) {
        throw takeFromExternrefTable0(ret[2]);
    }
    let v3;
    if (ret[0] !== 0) {
        v3 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v3;
}

/**
 * Where this identity's own person-follow tally lives in its main doc. From Rust because
 * the engagement loop writes it and a profile page reads it.
 * @returns {string}
 */
export function person_tally_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.person_tally_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The one record in `person_tally_collection`.
 * @returns {string}
 */
export function person_tally_rkey() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.person_tally_rkey();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The collection holding what this identity keeps — one record per pin.
 * @returns {string}
 */
export function pinned_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.pinned_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The rkey for one pin, from the logical item it keeps. The Curator's repack reads
 * these to learn what's in this identity's scope, so the spelling is shared.
 * @param {string} channel_id
 * @param {string} published_at
 * @returns {string}
 */
export function pinned_rkey(channel_id, published_at) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(published_at, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.pinned_rkey(ptr0, len0, ptr1, len1);
        deferred3_0 = ret[0];
        deferred3_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Split a value into indexed TXT records under a prefix.
 * @param {string} prefix
 * @param {string} value
 * @returns {string}
 */
export function pkarr_chunk_txt(prefix, value) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(prefix, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(value, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.pkarr_chunk_txt(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * The z-base32 public key for a 32-byte seed — the key a resolver looks up.
 * @param {Uint8Array} seed
 * @returns {string}
 */
export function pkarr_public_key(seed) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passArray8ToWasm0(seed, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.pkarr_public_key(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Publish TXT records signed by the key derived from `seed`, replacing whatever that
 * key previously pointed at. Takes seconds (DHT store latency); call in the background.
 * @param {Uint8Array} seed
 * @param {string} records_json
 * @returns {Promise<void>}
 */
export function pkarr_publish(seed, records_json) {
    const ptr0 = passArray8ToWasm0(seed, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(records_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.pkarr_publish(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Rejoin a value split under a prefix. Records arrive in any order and with
 * fully-qualified names (`_c0.<pubkey>`), which is how a resolve returns them. Anything
 * not matching the prefix is ignored, so an empty string means "nothing published here".
 * @param {string} records_json
 * @param {string} prefix
 * @returns {string}
 */
export function pkarr_rejoin_txt(records_json, prefix) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(records_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(prefix, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.pkarr_rejoin_txt(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * Resolve a `did:dht:<key>` (or bare key) to its current TXT records, as JSON. An
 * empty array means a relay answered that nothing is published — an ordinary outcome.
 * No relay answering rejects: that says nothing about the key.
 * @param {string} key
 * @returns {Promise<string>}
 */
export function pkarr_resolve(key) {
    const ptr0 = passStringToWasm0(key, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.pkarr_resolve(ptr0, len0);
    return ret;
}

/**
 * What publishing object `id` at `url` makes of the publish state `prev_json`, and the
 * generation it frees: `{"state": …, "reclaim": id | null}`. The commit's own rule apart
 * from any network, for the integration tier's fake.
 * @param {string | null | undefined} prev_json
 * @param {string} id
 * @param {string} url
 * @returns {string}
 */
export function publish_state_after(prev_json, id, url) {
    let deferred5_0;
    let deferred5_1;
    try {
        var ptr0 = isLikeNone(prev_json) ? 0 : passStringToWasm0(prev_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.publish_state_after(ptr0, len0, ptr1, len1, ptr2, len2);
        var ptr4 = ret[0];
        var len4 = ret[1];
        if (ret[3]) {
            ptr4 = 0; len4 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred5_0 = ptr4;
        deferred5_1 = len4;
        return getStringFromWasm0(ptr4, len4);
    } finally {
        wasm.__wbindgen_free(deferred5_0, deferred5_1, 1);
    }
}

/**
 * The rkey for one channel's publish state — the spelling the keep-alive loop looks
 * under, so the frontend has to write it the same way.
 * @param {string} channel_id
 * @returns {string}
 */
export function published_channel_rkey(channel_id) {
    let deferred2_0;
    let deferred2_1;
    try {
        const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.published_channel_rkey(ptr0, len0);
        deferred2_0 = ret[0];
        deferred2_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
    }
}

/**
 * The collection holding publish state.
 * @returns {string}
 */
export function published_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.published_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The rkey for the settings snapshot's publish state. Same contract as above: the
 * frontend writes it when it snapshots, the keep-alive loop reads it to know which
 * pointer to republish.
 * @returns {string}
 */
export function published_settings_rkey() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.published_settings_rkey();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The collection the pull loop keeps its per-channel marks in.
 * @returns {string}
 */
export function pull_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.pull_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Why a channel this identity reads is gone, from its pull mark's bytes, as
 * `pin_curator::gone::Why` serializes (`deleted`, `unadvertised`, `unpublished`,
 * `objectMissing`); `undefined` when the mark carries no verdict.
 * @param {Uint8Array} mark
 * @returns {string | undefined}
 */
export function pull_mark_gone(mark) {
    const ptr0 = passArray8ToWasm0(mark, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.pull_mark_gone(ptr0, len0);
    let v2;
    if (ret[0] !== 0) {
        v2 = getStringFromWasm0(ret[0], ret[1]).slice();
        wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
    }
    return v2;
}

/**
 * Write a record into a channel doc (author side only — a read replica rejects it
 * with "Attempted to insert to read only replica").
 * @param {string} ns_id
 * @param {string} collection
 * @param {string} rkey
 * @param {Uint8Array} value
 * @returns {Promise<void>}
 */
export function put_channel_record(ns_id, collection, rkey, value) {
    const ptr0 = passStringToWasm0(ns_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(collection, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(rkey, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ptr3 = passArray8ToWasm0(value, wasm.__wbindgen_malloc);
    const len3 = WASM_VECTOR_LEN;
    const ret = wasm.put_channel_record(ptr0, len0, ptr1, len1, ptr2, len2, ptr3, len3);
    return ret;
}

/**
 * Write a record. `value` is opaque bytes (the app's encrypted blob).
 * @param {string} collection
 * @param {string} rkey
 * @param {Uint8Array} value
 * @returns {Promise<void>}
 */
export function put_record(collection, rkey, value) {
    const ptr0 = passStringToWasm0(collection, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(rkey, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passArray8ToWasm0(value, wasm.__wbindgen_malloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.put_record(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * The channels this identity reads: its watches, plus each followed person's profile feed.
 *
 * The real function the pull loop and the channel-doc sync run, so the feed cannot come to
 * disagree with what the Curator keeps cached. `settings_json` is the frontend's settings
 * shape; `held_json` is `{did: DirectoryRecord}` for the followed people a record is held
 * for, and anyone missing from it comes back in `unsettled`.
 * @param {string} settings_json
 * @param {string} held_json
 * @returns {string}
 */
export function reading_channels(settings_json, held_json) {
    let deferred4_0;
    let deferred4_1;
    try {
        const ptr0 = passStringToWasm0(settings_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(held_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.reading_channels(ptr0, len0, ptr1, len1);
        var ptr3 = ret[0];
        var len3 = ret[1];
        if (ret[3]) {
            ptr3 = 0; len3 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred4_0 = ptr3;
        deferred4_1 = len3;
        return getStringFromWasm0(ptr3, len3);
    } finally {
        wasm.__wbindgen_free(deferred4_0, deferred4_1, 1);
    }
}

/**
 * The TXT prefix the settings locator's pointer is chunked under. Read from here
 * rather than spelled again in TypeScript, because the frontend publishes this record
 * and the Curator republishes it — and a mismatch writes the pointer somewhere no
 * reader looks, which recovery cannot tell apart from having no settings at all.
 * @returns {string}
 */
export function settings_pointer_prefix() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.settings_pointer_prefix();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Produce a shareable DocTicket for this identity's doc (write capability + this
 * node's relay address). A peer imports it to sync. Lets a second browser tab act
 * as a sync counterpart during dev.
 * @returns {Promise<string>}
 */
export function share() {
    const ret = wasm.share();
    return ret;
}

/**
 * Author side: mint a READ-mode ticket for a channel doc — the capability a
 * subscriber imports. Read-mode, so holding it can never write to the doc.
 * Call this while online; the ticket freezes the addresses known at this moment.
 * @param {string} ns_id
 * @returns {Promise<string>}
 */
export function share_channel_doc(ns_id) {
    const ptr0 = passStringToWasm0(ns_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.share_channel_doc(ptr0, len0);
    return ret;
}

/**
 * @returns {Promise<string>}
 */
export function sia_account_snapshot() {
    const ret = wasm.sia_account_snapshot();
    return ret;
}

/**
 * @returns {Promise<string | undefined>}
 */
export function sia_app_key_hex() {
    const ret = wasm.sia_app_key_hex();
    return ret;
}

/**
 * Restore a session from a stored AppKey. `false` means the indexer does not
 * recognise it — approval revoked, or never registered — which sends the user back
 * to the welcome screen rather than being an error worth reporting.
 * @param {string} app_key_hex
 * @param {string} indexer_url
 * @returns {Promise<boolean>}
 */
export function sia_connect(app_key_hex, indexer_url) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(indexer_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.sia_connect(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * @param {string} id
 * @returns {Promise<void>}
 */
export function sia_delete_object(id) {
    const ptr0 = passStringToWasm0(id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_delete_object(ptr0, len0);
    return ret;
}

/**
 * @param {string} url
 * @returns {Promise<Uint8Array>}
 */
export function sia_download_item(url) {
    const ptr0 = passStringToWasm0(url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_download_item(ptr0, len0);
    return ret;
}

/**
 * One object's bytes by id, for an object this identity holds — the read that needs no
 * published pointer. Errors rather than answering when it cannot be fetched.
 * @param {string} id
 * @returns {Promise<Uint8Array>}
 */
export function sia_download_object_by_id(id) {
    const ptr0 = passStringToWasm0(id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_download_object_by_id(ptr0, len0);
    return ret;
}

/**
 * @returns {string}
 */
export function sia_generate_recovery_phrase() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.sia_generate_recovery_phrase();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * One object's slabs by id, as JSON. `None` when it is not in scope — a normal
 * answer (repack asks about references that may already be gone), not an error.
 * @param {string} id
 * @returns {Promise<string | undefined>}
 */
export function sia_get_object_slabs(id) {
    const ptr0 = passStringToWasm0(id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_get_object_slabs(ptr0, len0);
    return ret;
}

/**
 * @returns {Promise<boolean>}
 */
export function sia_is_connected() {
    const ret = wasm.sia_is_connected();
    return ret;
}

/**
 * @returns {Promise<string>}
 */
export function sia_list_pinned_objects() {
    const ret = wasm.sia_list_pinned_objects();
    return ret;
}

/**
 * Whether a phrase is that existing account's. Registers nothing.
 * @param {string} mnemonic
 * @returns {Promise<boolean>}
 */
export function sia_matches_existing_app_key(mnemonic) {
    const ptr0 = passStringToWasm0(mnemonic, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_matches_existing_app_key(ptr0, len0);
    return ret;
}

/**
 * @param {string} url
 * @returns {Promise<string>}
 */
export function sia_pin_from_share_url(url) {
    const ptr0 = passStringToWasm0(url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_pin_from_share_url(ptr0, len0);
    return ret;
}

/**
 * @returns {Promise<void>}
 */
export function sia_prune_slabs() {
    const ret = wasm.sia_prune_slabs();
    return ret;
}

/**
 * The public key for an AppKey, as `ed25519:<hex>`.
 *
 * Pure, so the client can capture it at construction — the accessor that reads it
 * is synchronous, and the value is stamped into every published channel manifest.
 * @param {string} app_key_hex
 * @returns {string}
 */
export function sia_public_key(app_key_hex) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.sia_public_key(ptr0, len0);
        var ptr2 = ret[0];
        var len2 = ret[1];
        if (ret[3]) {
            ptr2 = 0; len2 = 0;
            throw takeFromExternrefTable0(ret[2]);
        }
        deferred3_0 = ptr2;
        deferred3_1 = len2;
        return getStringFromWasm0(ptr2, len2);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Whether the Sia account just approved with already has a Pin account.
 * @returns {Promise<boolean>}
 */
export function sia_reconnecting() {
    const ret = wasm.sia_reconnecting();
    return ret;
}

/**
 * Finish registration with the recovery phrase; returns the AppKey hex to persist.
 * @param {string} mnemonic
 * @returns {Promise<string>}
 */
export function sia_register(mnemonic) {
    const ptr0 = passStringToWasm0(mnemonic, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_register(ptr0, len0);
    return ret;
}

/**
 * Begin a connection and return the URL the user approves at.
 * @param {string} indexer_url
 * @returns {Promise<string>}
 */
export function sia_request_connection(indexer_url) {
    const ptr0 = passStringToWasm0(indexer_url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_request_connection(ptr0, len0);
    return ret;
}

/**
 * @param {string} url
 * @returns {Promise<string>}
 */
export function sia_resolve_object_id(url) {
    const ptr0 = passStringToWasm0(url, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_resolve_object_id(ptr0, len0);
    return ret;
}

/**
 * @param {Uint8Array} bytes
 * @param {Function | null} [on_shard]
 * @returns {Promise<string>}
 */
export function sia_upload_item(bytes, on_shard) {
    const ptr0 = passArray8ToWasm0(bytes, wasm.__wbindgen_malloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_upload_item(ptr0, len0, isLikeNone(on_shard) ? 0 : addToExternrefTable0(on_shard));
    return ret;
}

/**
 * Bin-pack several objects into shared slabs, preserving input order.
 *
 * Takes a JS array of `Uint8Array` rather than a framed blob: framing exists on the
 * desktop only because a raw IPC body is a single blob, which is not a constraint
 * here.
 * @param {Array<any>} items
 * @param {Function | null} [on_shard]
 * @returns {Promise<string>}
 */
export function sia_upload_items_packed(items, on_shard) {
    const ret = wasm.sia_upload_items_packed(items, isLikeNone(on_shard) ? 0 : addToExternrefTable0(on_shard));
    return ret;
}

/**
 * `Ok` for a well-formed phrase; the error carries why, for inline validation.
 * @param {string} phrase
 */
export function sia_validate_recovery_phrase(phrase) {
    const ptr0 = passStringToWasm0(phrase, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.sia_validate_recovery_phrase(ptr0, len0);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

/**
 * Block until the user approves at the indexer.
 *
 * One long call that polls internally until approval or expiry, rather than
 * something to re-drive from a timer. Safe to invoke twice (React strict mode mounts
 * effects twice); the second call sees an already-approved request and returns.
 * @returns {Promise<void>}
 */
export function sia_wait_for_approval() {
    const ret = wasm.sia_wait_for_approval();
    return ret;
}

/**
 * A channel's sighting rkey, from Rust so the frontend reads where the Curator writes.
 * @param {string} channel_id
 * @returns {string}
 */
export function sighting_channel_rkey(channel_id) {
    let deferred2_0;
    let deferred2_1;
    try {
        const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.sighting_channel_rkey(ptr0, len0);
        deferred2_0 = ret[0];
        deferred2_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
    }
}

/**
 * The collection holding what this identity has looked at.
 * @returns {string}
 */
export function sighting_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.sighting_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * A person's sighting rkey.
 * @param {string} did
 * @returns {string}
 */
export function sighting_person_rkey(did) {
    let deferred2_0;
    let deferred2_1;
    try {
        const ptr0 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.sighting_person_rkey(ptr0, len0);
        deferred2_0 = ret[0];
        deferred2_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred2_0, deferred2_1, 1);
    }
}

/**
 * Add the next piece of a staged file. Answers how much has been written in all.
 * @param {string} staged_id
 * @param {Uint8Array} bytes
 * @returns {Promise<number>}
 */
export function stage_append(staged_id, bytes) {
    const ptr0 = passStringToWasm0(staged_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArray8ToWasm0(bytes, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.stage_append(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Start a staged file. Answers `{stagedID, durable}` as JSON.
 * @returns {Promise<string>}
 */
export function stage_begin() {
    const ret = wasm.stage_begin();
    return ret;
}

/**
 * Let go of a staged file nothing will upload: a draft given up before its upload began.
 * @param {string} staged_id
 * @returns {Promise<void>}
 */
export function stage_discard(staged_id) {
    const ptr0 = passStringToWasm0(staged_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.stage_discard(ptr0, len0);
    return ret;
}

/**
 * Finish a staged file. Answers its size.
 * @param {string} staged_id
 * @returns {Promise<number>}
 */
export function stage_end(staged_id) {
    const ptr0 = passStringToWasm0(staged_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.stage_end(ptr0, len0);
    return ret;
}

export function start() {
    wasm.start();
}

/**
 * Start the channel-doc serve loop in this tab.
 *
 * Serves each owned channel as a live replica and keeps a read ticket published, so a
 * subscriber is pushed new posts rather than polling for them. It copies the sealed
 * manifest out of the main doc verbatim, so it needs no Sia session and never sees a
 * channel's content.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_channel_doc_loop(app_key_hex, cadence_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_channel_doc_loop(ptr0, len0, cadence_secs, on_pass);
    return ret;
}

/**
 * Start the channel live-sync loop in this tab.
 *
 * Imports each subscribed channel's doc from its author and writes what arrives into
 * `sub/<channelID>` — the same record the polling rung writes, so whatever renders is
 * already watching it.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {number} retry_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_channel_sync_loop(app_key_hex, cadence_secs, retry_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_channel_sync_loop(ptr0, len0, cadence_secs, retry_secs, on_pass);
    return ret;
}

/**
 * Start the delivery loop in this tab — knock this identity's endorsements through to
 * the people they are about.
 *
 * A tab dials exactly as well as a desktop, so this is the same loop from the same crate.
 * What differs is only how long it stays open to keep making the attempt — and an
 * endorsement it doesn't get to is one the next instance picks up, since the mark that
 * says what has been delivered lives in the doc they share.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {number} retry_secs
 * @param {number} settle_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_deliver_loop(app_key_hex, cadence_secs, retry_secs, settle_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_deliver_loop(ptr0, len0, cadence_secs, retry_secs, settle_secs, on_pass);
    return ret;
}

/**
 * Start the discovery loop in this tab — go and read some of the identities this one
 * knows about and has never looked at.
 *
 * A tab resolves and downloads exactly as well as a desktop, so this is the same loop
 * from the same crate. What differs is only how long it stays open to keep going: a tab
 * that reads eight identities and closes has genuinely widened the circle, because what
 * it recorded is in the doc every instance of this identity syncs.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_discover_loop(app_key_hex, cadence_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_discover_loop(ptr0, len0, cadence_secs, on_pass);
    return ret;
}

/**
 * Start the engagement loop in this tab — read what the graph endorsed, hold what
 * verifies, publish a tally per subject.
 *
 * The same loop a desktop runs, from the same crate. A tab reaches the network exactly as
 * well while it is open, so there is nothing about crawling that differs by device; what
 * differs is only how long it stays open to keep doing it.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {number} crawl_every
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_engagement_loop(app_key_hex, cadence_secs, crawl_every, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_engagement_loop(ptr0, len0, cadence_secs, crawl_every, on_pass);
    return ret;
}

/**
 * Start the identity-publishing loop in this tab — one packet under the did:dht key
 * carrying the directory pointer, the doc namespace, and every live endpoint.
 *
 * A tab publishes the same record a desktop does, from the same crate, because both
 * assemble it from the doc rather than from what they happen to know locally. That's
 * what stopped them overwriting each other.
 * @param {string} app_key_hex
 * @param {string} namespace_id
 * @param {number} cadence_secs
 * @param {number} retry_secs
 * @param {number} settle_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_identity_loop(app_key_hex, namespace_id, cadence_secs, retry_secs, settle_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(namespace_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.start_identity_loop(ptr0, len0, ptr1, len1, cadence_secs, retry_secs, settle_secs, on_pass);
    return ret;
}

/**
 * Start this instance's registration loop in this tab.
 *
 * A tab is a real endpoint of this identity — it can be synced with and dialed over
 * its relay — so it belongs in the published set while it's open. It registers as NOT
 * durable, which is the honest difference: a desktop stays up, a tab doesn't, and a
 * peer choosing among endpoints should know which is which.
 * @param {number} cadence_secs
 * @param {number} retry_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_instance_loop(cadence_secs, retry_secs, on_pass) {
    const ret = wasm.start_instance_loop(cadence_secs, retry_secs, on_pass);
    return ret;
}

/**
 * Start the Curator's locator keep-alive loop in this tab.
 *
 * The same loop the desktop runs, and it matters here for the same reason: an owned
 * channel whose locator ages off the DHT stops resolving for its subscribers, and a
 * tab is a full instance of the Curator rather than a lesser one. Uptime is what
 * differs — a tab republishes while it's open, a desktop while it's on.
 *
 * Needs no Sia session: republishing re-signs a pointer that already names its object.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_keep_alive_loop(app_key_hex, cadence_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_keep_alive_loop(ptr0, len0, cadence_secs, on_pass);
    return ret;
}

/**
 * Start the pending-command loop in this tab: it finishes what a command accepted
 * (`pin_curator::pending`). The loop the desktop runs; it needs a connected Sia session,
 * since finishing is commits and deletes. Idempotent.
 * @param {string} app_key_hex
 * @returns {Promise<void>}
 */
export function start_pending_loop(app_key_hex) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_pending_loop(ptr0, len0);
    return ret;
}

/**
 * Start the Curator's subscription pull loop in this tab.
 *
 * The same loop the desktop Curator runs, from the same crate — a tab is a shorter-
 * lived instance of the Curator, not a lesser one. What differs is uptime: this stops
 * when the tab closes, and a desktop's doesn't.
 *
 * Reports each pass to `on_pass` as a JSON `PullOutcome` (or an error string), which
 * is diagnostics only — the loop's actual output is the records it writes, and those
 * announce themselves on the change feed.
 *
 * Spawned locally rather than by the shared crate, because which executor a task
 * belongs on is a per-target question: here there is only one.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_pull_loop(app_key_hex, cadence_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_pull_loop(ptr0, len0, cadence_secs, on_pass);
    return ret;
}

/**
 * Start the instance rendezvous loop in this tab — advertise where this tab can be
 * reached, and sync with the identity's other instances.
 *
 * A tab is a full peer here, not a client: it publishes its own ticket and can be
 * synced FROM as well as syncing TO. It advertises as not-durable, which is the honest
 * difference — a peer choosing among endpoints should know which one will still be
 * there in an hour.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {number} retry_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_rendezvous_loop(app_key_hex, cadence_secs, retry_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_rendezvous_loop(ptr0, len0, cadence_secs, retry_secs, on_pass);
    return ret;
}

/**
 * Start the repack loop in this tab.
 *
 * The same loop the desktop Curator runs — scheduling isn't a capability boundary, so
 * a tab that's open tidies its own storage rather than waiting for a machine that
 * might not exist. It needs a connected Sia session, since every leg of a pass is a
 * Sia call.
 *
 * `now_secs` and `now_iso` come from the caller: wasm has no system clock, and the
 * loop is the wrong place to learn about one.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_repack_loop(app_key_hex, cadence_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_repack_loop(ptr0, len0, cadence_secs, on_pass);
    return ret;
}

/**
 * Start the doc-to-Sia snapshot loop in this tab.
 *
 * The identity's durability floor: whatever is in the doc, mirrored to Sia and named
 * by a published locator. One writer, reading the doc — it replaces a snapshot that
 * two React effects each took on their own debounce, racing on one pointer.
 * @param {string} app_key_hex
 * @param {number} cadence_secs
 * @param {number} settle_secs
 * @param {Function} on_pass
 * @returns {Promise<void>}
 */
export function start_snapshot_loop(app_key_hex, cadence_secs, settle_secs, on_pass) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_snapshot_loop(ptr0, len0, cadence_secs, settle_secs, on_pass);
    return ret;
}

/**
 * Join the peer(s) in `ticket` and live-sync this identity's doc with them.
 * `on_event` is invoked with a short label string per `LiveEvent` (insert-local /
 * insert-remote / sync-finished / neighbor-up|down) so the UI can show the loop is
 * alive. Subscribes BEFORE starting sync (mirroring iroh-docs' import_and_subscribe)
 * so no events are missed; the event pump runs on the local executor for the life
 * of the engine.
 *
 * NOTE (2026-07-25): the peer coordinates MUST include an address — the ticket
 * carries node id + relay URL + direct addrs. Dialing by a bare node id (letting
 * iroh discovery resolve it) does NOT work in the relay-only wasm/browser build
 * (no DNS resolver in the sandbox), so a rendezvous must publish the ticket/addr,
 * not just the id.
 * @param {string} ticket
 * @param {Function} on_event
 * @returns {Promise<void>}
 */
export function start_sync(ticket, on_event) {
    const ptr0 = passStringToWasm0(ticket, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.start_sync(ptr0, len0, on_event);
    return ret;
}

/**
 * This instance's iroh network status, classified EXACTLY as the native Curator
 * does (see src-tauri/src/curator.rs) so the Curate page can render one interface
 * over both — a browser tab is a full peer, not a lesser tier, and its status
 * should read the same way.
 *
 * The honest browser differences show up as values, not missing fields:
 * `directAddrs` is normally empty because a tab has no listening socket, so every
 * path runs through a relay. `online` (a relay is connected) is therefore what
 * makes this tab dialable — by a peer that already holds its ADDRESS, since
 * discovery-by-bare-id doesn't resolve in wasm (see the note on `start_sync`).
 * `rpcServing` / `heyQueued` are real here too: the Router accepts the same
 * pin-keeper/0 ALPN the native Curator does.
 * @returns {any}
 */
export function status() {
    const ret = wasm.status();
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * Report every change to this instance's own doc, as `(collection, rkey, kind)`.
 *
 * This is the repo's CHANGE FEED — the "state out" half of repo-as-only-contract.
 * The frontend never has to ask whether a record moved: whatever wrote it (a peer's
 * device syncing in, or this instance's own Curator work) announces it, and one
 * listener routes by collection to decide what to re-read. It replaces per-feature
 * polling, which is what the app did before: each consumer that cared about a
 * background write ran its own timer, and every new Curator job would have added
 * another.
 *
 * Faithful, not filtered — the engine reports what happened and the frontend decides
 * what it means:
 *   - Record events (`insert-local` / `insert-remote`) carry `collection` + `rkey`,
 *     split by `pin_derive::parse_record_key` so both engines decompose keys the
 *     same way.
 *   - Stream-level events (`content-ready`, `sync-finished`, neighbor up/down) aren't
 *     about one record and carry EMPTY strings for both. `content-ready` in
 *     particular still matters: iroh-blobs content LAGS the entry, so a reader that
 *     acted only on `insert-remote` can find the value not yet readable. An empty
 *     collection means "something landed — re-check what you care about."
 *   - Local writes are reported too, so a consumer can see its own write land.
 *     Filtering them out is the caller's job (`isRemoteChange` in docs.ts).
 *
 * One pump per engine; a second call is a no-op. Only `open()` (which rebuilds the
 * engine) clears that.
 * @param {Function} on_change
 * @returns {Promise<void>}
 */
export function subscribe_doc_changes(on_change) {
    const ret = wasm.subscribe_doc_changes(on_change);
    return ret;
}

/**
 * The collection where counts are cached for reading.
 * @returns {string}
 */
export function tally_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.tally_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Where one subject's count is cached. From Rust because the Curator's loops write
 * these records and the frontend reads them: an address spelled twice would have one
 * side writing where the other never looks, silently.
 * @param {string} channel_id
 * @param {string} subject
 * @returns {string}
 */
export function tally_rkey(channel_id, subject) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(subject, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.tally_rkey(ptr0, len0, ptr1, len1);
        deferred3_0 = ret[0];
        deferred3_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * The collection where a subject's conversation is cached for reading.
 * @returns {string}
 */
export function thread_collection() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.thread_collection();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * Where one subject's conversation is cached. From Rust for the reason `tally_rkey` is:
 * the Curator's loops write these records and the frontend reads them, and an address
 * spelled twice would have one side writing where the other never looks.
 * @param {string} channel_id
 * @param {string} subject
 * @returns {string}
 */
export function thread_rkey(channel_id, subject) {
    let deferred3_0;
    let deferred3_1;
    try {
        const ptr0 = passStringToWasm0(channel_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(subject, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len1 = WASM_VECTOR_LEN;
        const ret = wasm.thread_rkey(ptr0, len0, ptr1, len1);
        deferred3_0 = ret[0];
        deferred3_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred3_0, deferred3_1, 1);
    }
}

/**
 * Upload staged files under the request's upload id: `{uploadID, files: [{stagedID,
 * mimeType, filename?}]}`. Calls `on_progress(sent, expected)` per shard sent; `expected`
 * is an estimate, and `sent` can pass it. Answers the attachments, in order, as JSON.
 * @param {string} request
 * @param {Function} on_progress
 * @returns {Promise<string>}
 */
export function upload_staged(request, on_progress) {
    const ptr0 = passStringToWasm0(request, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.upload_staged(ptr0, len0, on_progress);
    return ret;
}

/**
 * A page landing on a channel: read it now through the crawl's network, record the
 * sighting, and answer with what was found, as JSON — `{"kind":"read","manifest":…}`,
 * `membersOnly` with its profile, `notInvited`, `opening`, `absent` or `unreachable`.
 * Needs the engine, not the discovery loop.
 * @param {string} app_key_hex
 * @param {Uint8Array} channel_key
 * @param {string} author
 * @returns {Promise<string>}
 */
export function visit_channel(app_key_hex, channel_key, author) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passArray8ToWasm0(channel_key, wasm.__wbindgen_malloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(author, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.visit_channel(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * A page landing on somebody (`pin_curator::visit_person`): read them along the ladder,
 * record them and the sighting, and answer with what was found — `{"kind":"read","record":
 * …,"freshness":"fresh"|"held"}`, `{"kind":"absent"}` or `{"kind":"unreachable","reason":
 * …}`. Needs the engine, not the discovery loop.
 * @param {string} app_key_hex
 * @param {string} did
 * @returns {Promise<string>}
 */
export function visit_person(app_key_hex, did) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(did, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ret = wasm.visit_person(ptr0, len0, ptr1, len1);
    return ret;
}

/**
 * Take a comment back, and ask delivery and the directory to run now.
 * @param {string} app_key_hex
 * @param {string} item_json
 * @param {string} comment_id
 * @returns {Promise<void>}
 */
export function withdraw_comment_command(app_key_hex, item_json, comment_id) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(comment_id, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.withdraw_comment_command(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}

/**
 * Withdraw a gesture, and ask delivery and the directory to run now.
 * @param {string} app_key_hex
 * @param {string} kind
 * @param {string} item_json
 * @returns {Promise<void>}
 */
export function withdraw_gesture(app_key_hex, kind, item_json) {
    const ptr0 = passStringToWasm0(app_key_hex, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ptr1 = passStringToWasm0(kind, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len1 = WASM_VECTOR_LEN;
    const ptr2 = passStringToWasm0(item_json, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len2 = WASM_VECTOR_LEN;
    const ret = wasm.withdraw_gesture(ptr0, len0, ptr1, len1, ptr2, len2);
    return ret;
}
function __wbg_get_imports() {
    const import0 = {
        __proto__: null,
        __wbg___wbindgen_boolean_get_fa956cfa2d1bd751: function(arg0) {
            const v = arg0;
            const ret = typeof(v) === 'boolean' ? v : undefined;
            return isLikeNone(ret) ? 0xFFFFFF : ret ? 1 : 0;
        },
        __wbg___wbindgen_debug_string_c25d447a39f5578f: function(arg0, arg1) {
            const ret = debugString(arg1);
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_is_function_1ff95bcc5517c252: function(arg0) {
            const ret = typeof(arg0) === 'function';
            return ret;
        },
        __wbg___wbindgen_is_object_a27215656b807791: function(arg0) {
            const val = arg0;
            const ret = typeof(val) === 'object' && val !== null;
            return ret;
        },
        __wbg___wbindgen_is_string_ea5e6cc2e4141dfe: function(arg0) {
            const ret = typeof(arg0) === 'string';
            return ret;
        },
        __wbg___wbindgen_is_undefined_c05833b95a3cf397: function(arg0) {
            const ret = arg0 === undefined;
            return ret;
        },
        __wbg___wbindgen_string_get_b0ca35b86a603356: function(arg0, arg1) {
            const obj = arg1;
            const ret = typeof(obj) === 'string' ? obj : undefined;
            var ptr1 = isLikeNone(ret) ? 0 : passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            var len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_throw_344f42d3211c4765: function(arg0, arg1) {
            throw new Error(getStringFromWasm0(arg0, arg1));
        },
        __wbg__wbg_cb_unref_fffb441def202758: function(arg0) {
            arg0._wbg_cb_unref();
        },
        __wbg_abort_807c9d22f53767f5: function(arg0) {
            const ret = arg0.abort();
            return ret;
        },
        __wbg_abort_8bae0f33e7833997: function(arg0) {
            arg0.abort();
        },
        __wbg_abort_962541bfa57985c4: function(arg0) {
            const ret = arg0.abort();
            return ret;
        },
        __wbg_abort_eee9248a6d680839: function(arg0, arg1) {
            arg0.abort(arg1);
        },
        __wbg_addEventListener_c33b246adf950d7c: function() { return handleError(function (arg0, arg1, arg2, arg3) {
            arg0.addEventListener(getStringFromWasm0(arg1, arg2), arg3);
        }, arguments); },
        __wbg_append_01c74e5c6b58aa64: function() { return handleError(function (arg0, arg1, arg2, arg3, arg4) {
            arg0.append(getStringFromWasm0(arg1, arg2), getStringFromWasm0(arg3, arg4));
        }, arguments); },
        __wbg_arrayBuffer_3b637f0fa65c5351: function() { return handleError(function (arg0) {
            const ret = arg0.arrayBuffer();
            return ret;
        }, arguments); },
        __wbg_arrayBuffer_a158e423a87ee756: function(arg0) {
            const ret = arg0.arrayBuffer();
            return ret;
        },
        __wbg_body_18c9f2ac15ead4b2: function(arg0) {
            const ret = arg0.body;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_buffer_54b87055582c8a81: function(arg0) {
            const ret = arg0.buffer;
            return ret;
        },
        __wbg_byobRequest_06b654bb15590436: function(arg0) {
            const ret = arg0.byobRequest;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_byteLength_41862ca4020b9c43: function(arg0) {
            const ret = arg0.byteLength;
            return ret;
        },
        __wbg_byteOffset_d42e18c4441f628b: function(arg0) {
            const ret = arg0.byteOffset;
            return ret;
        },
        __wbg_call_44b7209e1e252e6a: function() { return handleError(function (arg0, arg1, arg2, arg3, arg4) {
            const ret = arg0.call(arg1, arg2, arg3, arg4);
            return ret;
        }, arguments); },
        __wbg_call_8a2dd23819f8a60a: function() { return handleError(function (arg0, arg1) {
            const ret = arg0.call(arg1);
            return ret;
        }, arguments); },
        __wbg_call_a6e5c5dce5018821: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = arg0.call(arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_call_e3b662382210db98: function() { return handleError(function (arg0, arg1, arg2, arg3) {
            const ret = arg0.call(arg1, arg2, arg3);
            return ret;
        }, arguments); },
        __wbg_cancel_3983a93e24cc66b3: function(arg0) {
            const ret = arg0.cancel();
            return ret;
        },
        __wbg_cancel_3ba68e9bb6d68b37: function(arg0) {
            const ret = arg0.cancel();
            return ret;
        },
        __wbg_catch_c1a60df4c30d76d3: function(arg0, arg1) {
            const ret = arg0.catch(arg1);
            return ret;
        },
        __wbg_clearTimeout_113b1cde814ec762: function(arg0) {
            const ret = clearTimeout(arg0);
            return ret;
        },
        __wbg_clearTimeout_1daad5c6ee4fcd3b: function(arg0) {
            const ret = clearTimeout(arg0);
            return ret;
        },
        __wbg_clearTimeout_47a40e3be01ed7a3: function() { return handleError(function (arg0, arg1) {
            arg0.clearTimeout(arg1);
        }, arguments); },
        __wbg_clearTimeout_6b8d9a38b9263d65: function(arg0) {
            const ret = clearTimeout(arg0);
            return ret;
        },
        __wbg_close_175f8e039af34f61: function(arg0) {
            const ret = arg0.close();
            return ret;
        },
        __wbg_close_1e6096d41f7ce5d0: function(arg0) {
            const ret = arg0.close();
            return ret;
        },
        __wbg_close_249a23304523681b: function() { return handleError(function (arg0) {
            arg0.close();
        }, arguments); },
        __wbg_close_72d318d9c16e83ef: function() { return handleError(function (arg0) {
            arg0.close();
        }, arguments); },
        __wbg_close_9aa4d8117c23924b: function(arg0) {
            arg0.close();
        },
        __wbg_close_c65ca0257e895318: function() { return handleError(function (arg0) {
            arg0.close();
        }, arguments); },
        __wbg_closed_90dc91afa732ed57: function(arg0) {
            const ret = arg0.closed;
            return ret;
        },
        __wbg_code_1fc52b4142a112ac: function(arg0) {
            const ret = arg0.code;
            return ret;
        },
        __wbg_code_cb4327cfc515673b: function(arg0) {
            const ret = arg0.code;
            return ret;
        },
        __wbg_createBidirectionalStream_f9081daa37bad3ee: function(arg0) {
            const ret = arg0.createBidirectionalStream();
            return ret;
        },
        __wbg_createWritable_948844b52d1fa148: function(arg0, arg1) {
            const ret = arg0.createWritable(arg1);
            return ret;
        },
        __wbg_crypto_38df2bab126b63dc: function(arg0) {
            const ret = arg0.crypto;
            return ret;
        },
        __wbg_data_328de4280640da92: function(arg0) {
            const ret = arg0.data;
            return ret;
        },
        __wbg_done_3c9a7a115183bd7b: function(arg0) {
            const ret = arg0.done;
            return ret;
        },
        __wbg_done_89b2b13e91a60321: function(arg0) {
            const ret = arg0.done;
            return ret;
        },
        __wbg_enqueue_6d83b4c6281bafd6: function() { return handleError(function (arg0, arg1) {
            arg0.enqueue(arg1);
        }, arguments); },
        __wbg_entries_3d99c52a47728e2f: function(arg0) {
            const ret = arg0.entries();
            return ret;
        },
        __wbg_entries_900cefd6f70eb290: function(arg0) {
            const ret = arg0.entries();
            return ret;
        },
        __wbg_error_305b795b3467079e: function(arg0, arg1) {
            console.error(getStringFromWasm0(arg0, arg1));
        },
        __wbg_error_a6fa202b58aa1cd3: function(arg0, arg1) {
            let deferred0_0;
            let deferred0_1;
            try {
                deferred0_0 = arg0;
                deferred0_1 = arg1;
                console.error(getStringFromWasm0(arg0, arg1));
            } finally {
                wasm.__wbindgen_free(deferred0_0, deferred0_1, 1);
            }
        },
        __wbg_fetch_7a37768ab67c5bd8: function(arg0) {
            const ret = fetch(arg0);
            return ret;
        },
        __wbg_fetch_9dad4fe911207b37: function(arg0) {
            const ret = fetch(arg0);
            return ret;
        },
        __wbg_fetch_b5951fc96f52f786: function(arg0, arg1) {
            const ret = arg0.fetch(arg1);
            return ret;
        },
        __wbg_from_13e323c65fc8f464: function(arg0) {
            const ret = Array.from(arg0);
            return ret;
        },
        __wbg_getDirectoryHandle_cf175faf1a75a384: function(arg0, arg1, arg2, arg3) {
            const ret = arg0.getDirectoryHandle(getStringFromWasm0(arg1, arg2), arg3);
            return ret;
        },
        __wbg_getDirectory_389283588dfb8117: function(arg0) {
            const ret = arg0.getDirectory();
            return ret;
        },
        __wbg_getFileHandle_72de55ab3ca9ad57: function(arg0, arg1, arg2, arg3) {
            const ret = arg0.getFileHandle(getStringFromWasm0(arg1, arg2), arg3);
            return ret;
        },
        __wbg_getFile_bdc0144baa662031: function(arg0) {
            const ret = arg0.getFile();
            return ret;
        },
        __wbg_getRandomValues_c44a50d8cfdaebeb: function() { return handleError(function (arg0, arg1) {
            arg0.getRandomValues(arg1);
        }, arguments); },
        __wbg_getRandomValues_cc7f052a444bb2ce: function() { return handleError(function (arg0, arg1) {
            globalThis.crypto.getRandomValues(getArrayU8FromWasm0(arg0, arg1));
        }, arguments); },
        __wbg_getReader_7455d080fa48369b: function(arg0) {
            const ret = arg0.getReader();
            return ret;
        },
        __wbg_getReader_9facd4f899beac89: function() { return handleError(function (arg0) {
            const ret = arg0.getReader();
            return ret;
        }, arguments); },
        __wbg_getTime_d6f070c088c9b5ed: function(arg0) {
            const ret = arg0.getTime();
            return ret;
        },
        __wbg_getWriter_d71a99bcd847ccef: function() { return handleError(function (arg0) {
            const ret = arg0.getWriter();
            return ret;
        }, arguments); },
        __wbg_get_507a50627bffa49b: function(arg0, arg1) {
            const ret = arg0[arg1 >>> 0];
            return ret;
        },
        __wbg_get_78f252d074a84d0b: function() { return handleError(function (arg0, arg1) {
            const ret = Reflect.get(arg0, arg1);
            return ret;
        }, arguments); },
        __wbg_get_c7eb1f358a7654df: function() { return handleError(function (arg0, arg1) {
            const ret = Reflect.get(arg0, arg1);
            return ret;
        }, arguments); },
        __wbg_get_done_670108eb06ecbe46: function(arg0) {
            const ret = arg0.done;
            return isLikeNone(ret) ? 0xFFFFFF : ret ? 1 : 0;
        },
        __wbg_get_unchecked_6e0ad6d2a41b06f6: function(arg0, arg1) {
            const ret = arg0[arg1 >>> 0];
            return ret;
        },
        __wbg_get_value_f465f5be30aa0963: function(arg0) {
            const ret = arg0.value;
            return ret;
        },
        __wbg_has_8374cf06984d8bfc: function() { return handleError(function (arg0, arg1) {
            const ret = Reflect.has(arg0, arg1);
            return ret;
        }, arguments); },
        __wbg_headers_cf9c80f30e2a4eff: function(arg0) {
            const ret = arg0.headers;
            return ret;
        },
        __wbg_info_3596894c1cb088ca: function(arg0, arg1) {
            console.info(getStringFromWasm0(arg0, arg1));
        },
        __wbg_instanceof_ArrayBuffer_4480b9e0068a8adb: function(arg0) {
            let result;
            try {
                result = arg0 instanceof ArrayBuffer;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Blob_c6523f92a32c8695: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Blob;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Error_1fdac9f13a8181ba: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Error;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_FileSystemDirectoryHandle_c9ab7c5cdb7a7c30: function(arg0) {
            let result;
            try {
                result = arg0 instanceof FileSystemDirectoryHandle;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_FileSystemFileHandle_68e80b30532d5f04: function(arg0) {
            let result;
            try {
                result = arg0 instanceof FileSystemFileHandle;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Response_c8b64b2256f01bec: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Response;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Uint8Array_309b927aaf7a3fc7: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Uint8Array;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Window_05ba1ee4f6781663: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Window;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_WorkerGlobalScope_8ec07b5e040a41c3: function(arg0) {
            let result;
            try {
                result = arg0 instanceof WorkerGlobalScope;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_isArray_0677c962b281d01a: function(arg0) {
            const ret = Array.isArray(arg0);
            return ret;
        },
        __wbg_iterator_6f722e4a93058b71: function() {
            const ret = Symbol.iterator;
            return ret;
        },
        __wbg_length_1f0964f4a5e2c6d8: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_length_370319915dc99107: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_message_8326fb1d549bebc5: function(arg0) {
            const ret = arg0.message;
            return ret;
        },
        __wbg_message_fb0e6e7854e6ea7a: function(arg0, arg1) {
            const ret = arg1.message;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_msCrypto_bd5a034af96bcba6: function(arg0) {
            const ret = arg0.msCrypto;
            return ret;
        },
        __wbg_navigator_51379c10a84aeec9: function(arg0) {
            const ret = arg0.navigator;
            return ret;
        },
        __wbg_navigator_99621db14b3f1099: function(arg0) {
            const ret = arg0.navigator;
            return ret;
        },
        __wbg_new_0_3da9e97f24fc69be: function() {
            const ret = new Date();
            return ret;
        },
        __wbg_new_0d809930cd1354c6: function() { return handleError(function () {
            const ret = new Headers();
            return ret;
        }, arguments); },
        __wbg_new_227d7c05414eb861: function() {
            const ret = new Error();
            return ret;
        },
        __wbg_new_32b398fb48b6d94a: function() {
            const ret = new Array();
            return ret;
        },
        __wbg_new_4339b2a2675a03e3: function() { return handleError(function () {
            const ret = new AbortController();
            return ret;
        }, arguments); },
        __wbg_new_aec3e25493d729fe: function(arg0, arg1) {
            try {
                var state0 = {a: arg0, b: arg1};
                var cb0 = (arg0, arg1) => {
                    const a = state0.a;
                    state0.a = 0;
                    try {
                        return wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined_______true_(a, state0.b, arg0, arg1);
                    } finally {
                        state0.a = a;
                    }
                };
                const ret = new Promise(cb0);
                return ret;
            } finally {
                state0.a = 0;
            }
        },
        __wbg_new_b667d279fd5aa943: function(arg0, arg1) {
            const ret = new Error(getStringFromWasm0(arg0, arg1));
            return ret;
        },
        __wbg_new_bf8729ffe10e9ee7: function() { return handleError(function (arg0, arg1) {
            const ret = new WebSocket(getStringFromWasm0(arg0, arg1));
            return ret;
        }, arguments); },
        __wbg_new_cd45aabdf6073e84: function(arg0) {
            const ret = new Uint8Array(arg0);
            return ret;
        },
        __wbg_new_da52cf8fe3429cb2: function() {
            const ret = new Object();
            return ret;
        },
        __wbg_new_from_slice_77cdfb7977362f3c: function(arg0, arg1) {
            const ret = new Uint8Array(getArrayU8FromWasm0(arg0, arg1));
            return ret;
        },
        __wbg_new_typed_1824d93f294193e5: function(arg0, arg1) {
            try {
                var state0 = {a: arg0, b: arg1};
                var cb0 = (arg0, arg1) => {
                    const a = state0.a;
                    state0.a = 0;
                    try {
                        return wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined_______true_(a, state0.b, arg0, arg1);
                    } finally {
                        state0.a = a;
                    }
                };
                const ret = new Promise(cb0);
                return ret;
            } finally {
                state0.a = 0;
            }
        },
        __wbg_new_with_byte_offset_and_length_54c7724ee3ec7d82: function(arg0, arg1, arg2) {
            const ret = new Uint8Array(arg0, arg1 >>> 0, arg2 >>> 0);
            return ret;
        },
        __wbg_new_with_length_e6785c33c8e4cce8: function(arg0) {
            const ret = new Uint8Array(arg0 >>> 0);
            return ret;
        },
        __wbg_new_with_options_5b1cc213336d0b4c: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = new WebTransport(getStringFromWasm0(arg0, arg1), arg2);
            return ret;
        }, arguments); },
        __wbg_new_with_str_and_init_d95cbe11ce28e65e: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = new Request(getStringFromWasm0(arg0, arg1), arg2);
            return ret;
        }, arguments); },
        __wbg_new_with_str_sequence_2de2f569c29910ad: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = new WebSocket(getStringFromWasm0(arg0, arg1), arg2);
            return ret;
        }, arguments); },
        __wbg_new_with_u8_array_sequence_f0abc57daa021d87: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = new File(arg0, getStringFromWasm0(arg1, arg2));
            return ret;
        }, arguments); },
        __wbg_next_6dbf2c0ac8cde20f: function(arg0) {
            const ret = arg0.next;
            return ret;
        },
        __wbg_next_71f2aa1cb3d1e37e: function() { return handleError(function (arg0) {
            const ret = arg0.next();
            return ret;
        }, arguments); },
        __wbg_next_ebc566e34183d04a: function() { return handleError(function (arg0) {
            const ret = arg0.next();
            return ret;
        }, arguments); },
        __wbg_node_84ea875411254db1: function(arg0) {
            const ret = arg0.node;
            return ret;
        },
        __wbg_now_86c0d4ba3fa605b8: function() {
            const ret = Date.now();
            return ret;
        },
        __wbg_now_e7c6795a7f81e10f: function(arg0) {
            const ret = arg0.now();
            return ret;
        },
        __wbg_performance_3fcf6e32a7e1ed0a: function(arg0) {
            const ret = arg0.performance;
            return ret;
        },
        __wbg_process_44c7a14e11e9f69e: function(arg0) {
            const ret = arg0.process;
            return ret;
        },
        __wbg_protocol_14b3b1c4bf71cd4a: function(arg0, arg1) {
            const ret = arg1.protocol;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_prototypesetcall_4770620bbe4688a0: function(arg0, arg1, arg2) {
            Uint8Array.prototype.set.call(getArrayU8FromWasm0(arg0, arg1), arg2);
        },
        __wbg_push_d2ae3af0c1217ae6: function(arg0, arg1) {
            const ret = arg0.push(arg1);
            return ret;
        },
        __wbg_queueMicrotask_0ab5b2d2393e99b9: function(arg0) {
            const ret = arg0.queueMicrotask;
            return ret;
        },
        __wbg_queueMicrotask_6a09b7bc46549209: function(arg0) {
            queueMicrotask(arg0);
        },
        __wbg_randomFillSync_6c25eac9869eb53c: function() { return handleError(function (arg0, arg1) {
            arg0.randomFillSync(arg1);
        }, arguments); },
        __wbg_read_8afa15f12a160ef8: function(arg0) {
            const ret = arg0.read();
            return ret;
        },
        __wbg_readable_41ceb106ca6ebcbe: function(arg0) {
            const ret = arg0.readable;
            return ret;
        },
        __wbg_readyState_50bc38c2a9e83db6: function(arg0) {
            const ret = arg0.readyState;
            return ret;
        },
        __wbg_ready_e4dad560377c42e6: function(arg0) {
            const ret = arg0.ready;
            return ret;
        },
        __wbg_reason_5dc8e429d537d6a9: function(arg0, arg1) {
            const ret = arg1.reason;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_releaseLock_5b92874cad775644: function(arg0) {
            arg0.releaseLock();
        },
        __wbg_removeEntry_e38219fa4a98cfb3: function(arg0, arg1, arg2) {
            const ret = arg0.removeEntry(getStringFromWasm0(arg1, arg2));
            return ret;
        },
        __wbg_removeEventListener_eb8291c80ca9056d: function() { return handleError(function (arg0, arg1, arg2, arg3) {
            arg0.removeEventListener(getStringFromWasm0(arg1, arg2), arg3);
        }, arguments); },
        __wbg_require_b4edbdcf3e2a1ef0: function() { return handleError(function () {
            const ret = module.require;
            return ret;
        }, arguments); },
        __wbg_resolve_2191a4dfe481c25b: function(arg0) {
            const ret = Promise.resolve(arg0);
            return ret;
        },
        __wbg_respond_510e32df8aeb6817: function() { return handleError(function (arg0, arg1) {
            arg0.respond(arg1 >>> 0);
        }, arguments); },
        __wbg_send_a321b376d40ec867: function() { return handleError(function (arg0, arg1, arg2) {
            arg0.send(getArrayU8FromWasm0(arg1, arg2));
        }, arguments); },
        __wbg_send_df98dd5ede9b3f4d: function() { return handleError(function (arg0, arg1, arg2) {
            arg0.send(getStringFromWasm0(arg1, arg2));
        }, arguments); },
        __wbg_setTimeout_6613a51400c1bf9f: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = arg0.setTimeout(arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_setTimeout_b4a9096784635514: function(arg0, arg1) {
            const ret = setTimeout(arg0, arg1);
            return ret;
        },
        __wbg_setTimeout_ef24d2fc3ad97385: function() { return handleError(function (arg0, arg1) {
            const ret = setTimeout(arg0, arg1);
            return ret;
        }, arguments); },
        __wbg_setTimeout_f757f00851f76c42: function(arg0, arg1) {
            const ret = setTimeout(arg0, arg1);
            return ret;
        },
        __wbg_set_4d7dd76f3dae2926: function(arg0, arg1, arg2) {
            arg0.set(getArrayU8FromWasm0(arg1, arg2));
        },
        __wbg_set_8535240470bf2500: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = Reflect.set(arg0, arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_set_binaryType_a37b086c78ca7c29: function(arg0, arg1) {
            arg0.binaryType = __wbindgen_enum_BinaryType[arg1];
        },
        __wbg_set_body_029f2d171e0a005f: function(arg0, arg1) {
            arg0.body = arg1;
        },
        __wbg_set_cache_b4a740b195c051f4: function(arg0, arg1) {
            arg0.cache = __wbindgen_enum_RequestCache[arg1];
        },
        __wbg_set_create_a807a6e9ac628698: function(arg0, arg1) {
            arg0.create = arg1 !== 0;
        },
        __wbg_set_create_fa1dfa475fac91e9: function(arg0, arg1) {
            arg0.create = arg1 !== 0;
        },
        __wbg_set_credentials_bb34a40189e3b43b: function(arg0, arg1) {
            arg0.credentials = __wbindgen_enum_RequestCredentials[arg1];
        },
        __wbg_set_handle_event_dd6bc370a8cb4486: function(arg0, arg1) {
            arg0.handleEvent = arg1;
        },
        __wbg_set_headers_9c61d123c3ee1f10: function(arg0, arg1) {
            arg0.headers = arg1;
        },
        __wbg_set_keep_existing_data_afe338638152ceb3: function(arg0, arg1) {
            arg0.keepExistingData = arg1 !== 0;
        },
        __wbg_set_method_5532d59b92d76467: function(arg0, arg1, arg2) {
            arg0.method = getStringFromWasm0(arg1, arg2);
        },
        __wbg_set_mode_66c79886ad78fc05: function(arg0, arg1) {
            arg0.mode = __wbindgen_enum_RequestMode[arg1];
        },
        __wbg_set_onclose_f706475385ecce07: function(arg0, arg1) {
            arg0.onclose = arg1;
        },
        __wbg_set_onerror_9f5773fd31512333: function(arg0, arg1) {
            arg0.onerror = arg1;
        },
        __wbg_set_onmessage_836d2f72130b4706: function(arg0, arg1) {
            arg0.onmessage = arg1;
        },
        __wbg_set_onopen_4f65470ae522a61a: function(arg0, arg1) {
            arg0.onopen = arg1;
        },
        __wbg_set_referrer_02890bb2de855af1: function(arg0, arg1, arg2) {
            arg0.referrer = getStringFromWasm0(arg1, arg2);
        },
        __wbg_set_referrer_policy_e49a6d0d7473fd16: function(arg0, arg1) {
            arg0.referrerPolicy = __wbindgen_enum_ReferrerPolicy[arg1];
        },
        __wbg_set_signal_c4ef8faddb4c1446: function(arg0, arg1) {
            arg0.signal = arg1;
        },
        __wbg_signal_dad7cb35193abd31: function(arg0) {
            const ret = arg0.signal;
            return ret;
        },
        __wbg_size_6304a694765921a9: function(arg0) {
            const ret = arg0.size;
            return ret;
        },
        __wbg_slice_7c7553e3b38b0ddb: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = arg0.slice(arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_stack_3b0d974bbf31e44f: function(arg0, arg1) {
            const ret = arg1.stack;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_static_accessor_GLOBAL_4ef717fb391d88b7: function() {
            const ret = typeof global === 'undefined' ? null : global;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_GLOBAL_THIS_8d1badc68b5a74f4: function() {
            const ret = typeof globalThis === 'undefined' ? null : globalThis;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_SELF_146583524fe1469b: function() {
            const ret = typeof self === 'undefined' ? null : self;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_WINDOW_f2829a2234d7819e: function() {
            const ret = typeof window === 'undefined' ? null : window;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_status_c45b3b9b3033184a: function(arg0) {
            const ret = arg0.status;
            return ret;
        },
        __wbg_storage_3c893ad40b9e831e: function(arg0) {
            const ret = arg0.storage;
            return ret;
        },
        __wbg_storage_756400487605531a: function(arg0) {
            const ret = arg0.storage;
            return ret;
        },
        __wbg_stringify_b54333f60f1e4dad: function() { return handleError(function (arg0) {
            const ret = JSON.stringify(arg0);
            return ret;
        }, arguments); },
        __wbg_subarray_3ed232c8a6baee09: function(arg0, arg1, arg2) {
            const ret = arg0.subarray(arg1 >>> 0, arg2 >>> 0);
            return ret;
        },
        __wbg_text_d3a29f7525a132c3: function() { return handleError(function (arg0) {
            const ret = arg0.text();
            return ret;
        }, arguments); },
        __wbg_then_16d107c451e9905d: function(arg0, arg1, arg2) {
            const ret = arg0.then(arg1, arg2);
            return ret;
        },
        __wbg_then_6ec10ae38b3e92f7: function(arg0, arg1) {
            const ret = arg0.then(arg1);
            return ret;
        },
        __wbg_toISOString_706fbe321055ee58: function(arg0) {
            const ret = arg0.toISOString();
            return ret;
        },
        __wbg_url_a410c0bec2fb1b2c: function(arg0, arg1) {
            const ret = arg1.url;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_url_abdb8fb08377f8c0: function(arg0, arg1) {
            const ret = arg1.url;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_value_a5d5488a9589444a: function(arg0) {
            const ret = arg0.value;
            return ret;
        },
        __wbg_value_f7694747cec9f8ff: function(arg0) {
            const ret = arg0.value;
            return ret;
        },
        __wbg_versions_276b2795b1c6a219: function(arg0) {
            const ret = arg0.versions;
            return ret;
        },
        __wbg_view_21f1d4a4f175dfa9: function(arg0) {
            const ret = arg0.view;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_warn_7c660e73cc1d187f: function(arg0, arg1) {
            console.warn(getStringFromWasm0(arg0, arg1));
        },
        __wbg_wasClean_3c7aa2335da09e74: function(arg0) {
            const ret = arg0.wasClean;
            return ret;
        },
        __wbg_writable_c905da49f8095567: function(arg0) {
            const ret = arg0.writable;
            return ret;
        },
        __wbg_write_65f9b97b832da300: function() { return handleError(function (arg0, arg1) {
            const ret = arg0.write(arg1);
            return ret;
        }, arguments); },
        __wbg_write_f6dc0059c3feedce: function(arg0, arg1) {
            const ret = arg0.write(arg1);
            return ret;
        },
        __wbindgen_cast_0000000000000001: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [Externref], shim_idx: 2178, ret: Result(Unit), inner_ret: Some(Result(Unit)) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_);
            return ret;
        },
        __wbindgen_cast_0000000000000002: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [Externref], shim_idx: 6556, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue______true_);
            return ret;
        },
        __wbindgen_cast_0000000000000003: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [Externref], shim_idx: 8623, ret: Result(Unit), inner_ret: Some(Result(Unit)) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_);
            return ret;
        },
        __wbindgen_cast_0000000000000004: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("CloseEvent")], shim_idx: 5838, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_CloseEvent__CloseEvent______true_);
            return ret;
        },
        __wbindgen_cast_0000000000000005: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("IteratorResult<any>")], shim_idx: 1590, ret: Result(Unit), inner_ret: Some(Result(Unit)) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___IteratorNext__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_);
            return ret;
        },
        __wbindgen_cast_0000000000000006: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("MessageEvent")], shim_idx: 7224, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_MessageEvent__MessageEvent______true_);
            return ret;
        },
        __wbindgen_cast_0000000000000007: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("WebTransportBidirectionalStream")], shim_idx: 2178, ret: Result(Unit), inner_ret: Some(Result(Unit)) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__6);
            return ret;
        },
        __wbindgen_cast_0000000000000008: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("undefined")], shim_idx: 2178, ret: Result(Unit), inner_ret: Some(Result(Unit)) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__7);
            return ret;
        },
        __wbindgen_cast_0000000000000009: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [], shim_idx: 2695, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true_);
            return ret;
        },
        __wbindgen_cast_000000000000000a: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [], shim_idx: 6480, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__1_);
            return ret;
        },
        __wbindgen_cast_000000000000000b: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [], shim_idx: 6762, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__2_);
            return ret;
        },
        __wbindgen_cast_000000000000000c: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [], shim_idx: 6767, ret: Unit, inner_ret: Some(Unit) }, mutable: false }) -> Externref`.
            const ret = makeClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__3_);
            return ret;
        },
        __wbindgen_cast_000000000000000d: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [], shim_idx: 8591, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__4_);
            return ret;
        },
        __wbindgen_cast_000000000000000e: function(arg0) {
            // Cast intrinsic for `F64 -> Externref`.
            const ret = arg0;
            return ret;
        },
        __wbindgen_cast_000000000000000f: function(arg0, arg1) {
            // Cast intrinsic for `Ref(Slice(U8)) -> NamedExternref("Uint8Array")`.
            const ret = getArrayU8FromWasm0(arg0, arg1);
            return ret;
        },
        __wbindgen_cast_0000000000000010: function(arg0, arg1) {
            // Cast intrinsic for `Ref(String) -> Externref`.
            const ret = getStringFromWasm0(arg0, arg1);
            return ret;
        },
        __wbindgen_cast_0000000000000011: function(arg0, arg1) {
            var v0 = getArrayU8FromWasm0(arg0, arg1).slice();
            wasm.__wbindgen_free(arg0, arg1 * 1, 1);
            // Cast intrinsic for `Vector(U8) -> Externref`.
            const ret = v0;
            return ret;
        },
        __wbindgen_init_externref_table: function() {
            const table = wasm.__wbindgen_externrefs;
            const offset = table.grow(4);
            table.set(0, undefined);
            table.set(offset + 0, undefined);
            table.set(offset + 1, null);
            table.set(offset + 2, true);
            table.set(offset + 3, false);
        },
    };
    return {
        __proto__: null,
        "./pin_core_bg.js": import0,
    };
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true_(arg0, arg1) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true_(arg0, arg1);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__1_(arg0, arg1) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__1_(arg0, arg1);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__2_(arg0, arg1) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__2_(arg0, arg1);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__3_(arg0, arg1) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__3_(arg0, arg1);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__4_(arg0, arg1) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke_______true__4_(arg0, arg1);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue______true_(arg0, arg1, arg2) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue______true_(arg0, arg1, arg2);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_CloseEvent__CloseEvent______true_(arg0, arg1, arg2) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_CloseEvent__CloseEvent______true_(arg0, arg1, arg2);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_MessageEvent__MessageEvent______true_(arg0, arg1, arg2) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___web_sys_27959b146be98047___features__gen_MessageEvent__MessageEvent______true_(arg0, arg1, arg2);
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_(arg0, arg1, arg2) {
    const ret = wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_(arg0, arg1, arg2);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_(arg0, arg1, arg2) {
    const ret = wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___JsValue__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_(arg0, arg1, arg2);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___IteratorNext__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_(arg0, arg1, arg2) {
    const ret = wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___IteratorNext__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true_(arg0, arg1, arg2);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__6(arg0, arg1, arg2) {
    const ret = wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__6(arg0, arg1, arg2);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__7(arg0, arg1, arg2) {
    const ret = wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined__core_ed718c3d60ebd546___result__Result_____wasm_bindgen_cbb4f0427aa5c0fa___JsError___true__7(arg0, arg1, arg2);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

function wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined_______true_(arg0, arg1, arg2, arg3) {
    wasm.wasm_bindgen_cbb4f0427aa5c0fa___convert__closures_____invoke___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined___js_sys_9af1644948416271___Function_fn_wasm_bindgen_cbb4f0427aa5c0fa___JsValue_____wasm_bindgen_cbb4f0427aa5c0fa___sys__Undefined_______true_(arg0, arg1, arg2, arg3);
}


const __wbindgen_enum_BinaryType = ["blob", "arraybuffer"];


const __wbindgen_enum_ReadableStreamType = ["bytes"];


const __wbindgen_enum_ReferrerPolicy = ["", "no-referrer", "no-referrer-when-downgrade", "origin", "origin-when-cross-origin", "unsafe-url", "same-origin", "strict-origin", "strict-origin-when-cross-origin"];


const __wbindgen_enum_RequestCache = ["default", "no-store", "reload", "no-cache", "force-cache", "only-if-cached"];


const __wbindgen_enum_RequestCredentials = ["omit", "same-origin", "include"];


const __wbindgen_enum_RequestMode = ["same-origin", "no-cors", "cors", "navigate"];
const IntoUnderlyingByteSourceFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_intounderlyingbytesource_free(ptr, 1));
const IntoUnderlyingSinkFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_intounderlyingsink_free(ptr, 1));
const IntoUnderlyingSourceFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_intounderlyingsource_free(ptr, 1));

function addToExternrefTable0(obj) {
    const idx = wasm.__externref_table_alloc();
    wasm.__wbindgen_externrefs.set(idx, obj);
    return idx;
}

const CLOSURE_DTORS = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(state => wasm.__wbindgen_destroy_closure(state.a, state.b));

function debugString(val) {
    // primitive types
    const type = typeof val;
    if (type == 'number' || type == 'boolean' || val == null) {
        return  `${val}`;
    }
    if (type == 'string') {
        return `"${val}"`;
    }
    if (type == 'symbol') {
        const description = val.description;
        if (description == null) {
            return 'Symbol';
        } else {
            return `Symbol(${description})`;
        }
    }
    if (type == 'function') {
        const name = val.name;
        if (typeof name == 'string' && name.length > 0) {
            return `Function(${name})`;
        } else {
            return 'Function';
        }
    }
    // objects
    if (Array.isArray(val)) {
        const length = val.length;
        let debug = '[';
        if (length > 0) {
            debug += debugString(val[0]);
        }
        for(let i = 1; i < length; i++) {
            debug += ', ' + debugString(val[i]);
        }
        debug += ']';
        return debug;
    }
    // Test for built-in
    const builtInMatches = /\[object ([^\]]+)\]/.exec(toString.call(val));
    let className;
    if (builtInMatches && builtInMatches.length > 1) {
        className = builtInMatches[1];
    } else {
        // Failed to match the standard '[object ClassName]'
        return toString.call(val);
    }
    if (className == 'Object') {
        // we're a user defined class or Object
        // JSON.stringify avoids problems with cycles, and is generally much
        // easier than looping through ownProperties of `val`.
        try {
            return 'Object(' + JSON.stringify(val) + ')';
        } catch (_) {
            return 'Object';
        }
    }
    // errors
    if (val instanceof Error) {
        return `${val.name}: ${val.message}\n${val.stack}`;
    }
    // TODO we could test for more things here, like `Set`s and `Map`s.
    return className;
}

function getArrayJsValueFromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    const mem = getDataViewMemory0();
    const result = [];
    for (let i = ptr; i < ptr + 4 * len; i += 4) {
        result.push(wasm.__wbindgen_externrefs.get(mem.getUint32(i, true)));
    }
    wasm.__externref_drop_slice(ptr, len);
    return result;
}

function getArrayU8FromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    return getUint8ArrayMemory0().subarray(ptr / 1, ptr / 1 + len);
}

let cachedDataViewMemory0 = null;
function getDataViewMemory0() {
    if (cachedDataViewMemory0 === null || cachedDataViewMemory0.buffer.detached === true || (cachedDataViewMemory0.buffer.detached === undefined && cachedDataViewMemory0.buffer !== wasm.memory.buffer)) {
        cachedDataViewMemory0 = new DataView(wasm.memory.buffer);
    }
    return cachedDataViewMemory0;
}

function getStringFromWasm0(ptr, len) {
    return decodeText(ptr >>> 0, len);
}

let cachedUint8ArrayMemory0 = null;
function getUint8ArrayMemory0() {
    if (cachedUint8ArrayMemory0 === null || cachedUint8ArrayMemory0.byteLength === 0) {
        cachedUint8ArrayMemory0 = new Uint8Array(wasm.memory.buffer);
    }
    return cachedUint8ArrayMemory0;
}

function handleError(f, args) {
    try {
        return f.apply(this, args);
    } catch (e) {
        const idx = addToExternrefTable0(e);
        wasm.__wbindgen_exn_store(idx);
    }
}

function isLikeNone(x) {
    return x === undefined || x === null;
}

function makeClosure(arg0, arg1, f) {
    const state = { a: arg0, b: arg1, cnt: 1 };
    const real = (...args) => {

        // First up with a closure we increment the internal reference
        // count. This ensures that the Rust closure environment won't
        // be deallocated while we're invoking it.
        state.cnt++;
        try {
            return f(state.a, state.b, ...args);
        } finally {
            real._wbg_cb_unref();
        }
    };
    real._wbg_cb_unref = () => {
        if (--state.cnt === 0) {
            wasm.__wbindgen_destroy_closure(state.a, state.b);
            state.a = 0;
            CLOSURE_DTORS.unregister(state);
        }
    };
    CLOSURE_DTORS.register(real, state, state);
    return real;
}

function makeMutClosure(arg0, arg1, f) {
    const state = { a: arg0, b: arg1, cnt: 1 };
    const real = (...args) => {

        // First up with a closure we increment the internal reference
        // count. This ensures that the Rust closure environment won't
        // be deallocated while we're invoking it.
        state.cnt++;
        const a = state.a;
        state.a = 0;
        try {
            return f(a, state.b, ...args);
        } finally {
            state.a = a;
            real._wbg_cb_unref();
        }
    };
    real._wbg_cb_unref = () => {
        if (--state.cnt === 0) {
            wasm.__wbindgen_destroy_closure(state.a, state.b);
            state.a = 0;
            CLOSURE_DTORS.unregister(state);
        }
    };
    CLOSURE_DTORS.register(real, state, state);
    return real;
}

function passArray8ToWasm0(arg, malloc) {
    const ptr = malloc(arg.length * 1, 1) >>> 0;
    getUint8ArrayMemory0().set(arg, ptr / 1);
    WASM_VECTOR_LEN = arg.length;
    return ptr;
}

function passArrayJsValueToWasm0(array, malloc) {
    const ptr = malloc(array.length * 4, 4) >>> 0;
    for (let i = 0; i < array.length; i++) {
        const add = addToExternrefTable0(array[i]);
        getDataViewMemory0().setUint32(ptr + 4 * i, add, true);
    }
    WASM_VECTOR_LEN = array.length;
    return ptr;
}

function passStringToWasm0(arg, malloc, realloc) {
    if (realloc === undefined) {
        const buf = cachedTextEncoder.encode(arg);
        const ptr = malloc(buf.length, 1) >>> 0;
        getUint8ArrayMemory0().subarray(ptr, ptr + buf.length).set(buf);
        WASM_VECTOR_LEN = buf.length;
        return ptr;
    }

    let len = arg.length;
    let ptr = malloc(len, 1) >>> 0;

    const mem = getUint8ArrayMemory0();

    let offset = 0;

    for (; offset < len; offset++) {
        const code = arg.charCodeAt(offset);
        if (code > 0x7F) break;
        mem[ptr + offset] = code;
    }
    if (offset !== len) {
        if (offset !== 0) {
            arg = arg.slice(offset);
        }
        ptr = realloc(ptr, len, len = offset + arg.length * 3, 1) >>> 0;
        const view = getUint8ArrayMemory0().subarray(ptr + offset, ptr + len);
        const ret = cachedTextEncoder.encodeInto(arg, view);

        offset += ret.written;
        ptr = realloc(ptr, len, offset, 1) >>> 0;
    }

    WASM_VECTOR_LEN = offset;
    return ptr;
}

function takeFromExternrefTable0(idx) {
    const value = wasm.__wbindgen_externrefs.get(idx);
    wasm.__externref_table_dealloc(idx);
    return value;
}

let cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
cachedTextDecoder.decode();
const MAX_SAFARI_DECODE_BYTES = 2146435072;
let numBytesDecoded = 0;
function decodeText(ptr, len) {
    numBytesDecoded += len;
    if (numBytesDecoded >= MAX_SAFARI_DECODE_BYTES) {
        cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
        cachedTextDecoder.decode();
        numBytesDecoded = len;
    }
    return cachedTextDecoder.decode(getUint8ArrayMemory0().subarray(ptr, ptr + len));
}

const cachedTextEncoder = new TextEncoder();

if (!('encodeInto' in cachedTextEncoder)) {
    cachedTextEncoder.encodeInto = function (arg, view) {
        const buf = cachedTextEncoder.encode(arg);
        view.set(buf);
        return {
            read: arg.length,
            written: buf.length
        };
    };
}

let WASM_VECTOR_LEN = 0;

let wasmModule, wasmInstance, wasm;
function __wbg_finalize_init(instance, module) {
    wasmInstance = instance;
    wasm = instance.exports;
    wasmModule = module;
    cachedDataViewMemory0 = null;
    cachedUint8ArrayMemory0 = null;
    wasm.__wbindgen_start();
    return wasm;
}

async function __wbg_load(module, imports) {
    if (typeof Response === 'function' && module instanceof Response) {
        if (typeof WebAssembly.instantiateStreaming === 'function') {
            try {
                return await WebAssembly.instantiateStreaming(module, imports);
            } catch (e) {
                const validResponse = module.ok && expectedResponseType(module.type);

                if (validResponse && module.headers.get('Content-Type') !== 'application/wasm') {
                    console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n", e);

                } else { throw e; }
            }
        }

        const bytes = await module.arrayBuffer();
        return await WebAssembly.instantiate(bytes, imports);
    } else {
        const instance = await WebAssembly.instantiate(module, imports);

        if (instance instanceof WebAssembly.Instance) {
            return { instance, module };
        } else {
            return instance;
        }
    }

    function expectedResponseType(type) {
        switch (type) {
            case 'basic': case 'cors': case 'default': return true;
        }
        return false;
    }
}

function initSync(module) {
    if (wasm !== undefined) return wasm;


    if (module !== undefined) {
        if (Object.getPrototypeOf(module) === Object.prototype) {
            ({module} = module)
        } else {
            console.warn('using deprecated parameters for `initSync()`; pass a single object instead')
        }
    }

    const imports = __wbg_get_imports();
    if (!(module instanceof WebAssembly.Module)) {
        module = new WebAssembly.Module(module);
    }
    const instance = new WebAssembly.Instance(module, imports);
    return __wbg_finalize_init(instance, module);
}

async function __wbg_init(module_or_path) {
    if (wasm !== undefined) return wasm;


    if (module_or_path !== undefined) {
        if (Object.getPrototypeOf(module_or_path) === Object.prototype) {
            ({module_or_path} = module_or_path)
        } else {
            console.warn('using deprecated parameters for the initialization function; pass a single object instead')
        }
    }

    if (module_or_path === undefined) {
        module_or_path = new URL('pin_core_bg.wasm', import.meta.url);
    }
    const imports = __wbg_get_imports();

    if (typeof module_or_path === 'string' || (typeof Request === 'function' && module_or_path instanceof Request) || (typeof URL === 'function' && module_or_path instanceof URL)) {
        module_or_path = fetch(module_or_path);
    }

    const { instance, module } = await __wbg_load(await module_or_path, imports);

    return __wbg_finalize_init(instance, module);
}

export { initSync, __wbg_init as default };
