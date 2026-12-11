package app.djhx.memo

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject

/** Selection and undo receipts for the list of notes in the current space. */
internal class MemoNoteSelection(private val gateway: CoreBridge) {
    var selecting by mutableStateOf(false)
        private set
    var ids by mutableStateOf(emptySet<String>())
        private set
    var undo by mutableStateOf<MemoModel.TrashUndo?>(null)
        private set
    private var undoSerial = 0L

    fun cancel() {
        selecting = false
        ids = emptySet()
    }

    fun toggle(id: String) {
        selecting = true
        ids = if (id in ids) ids - id else ids + id
    }

    fun selectAll(notes: List<JSONObject>) {
        selecting = true
        ids = noteIds(notes)
    }

    fun toggleAll(notes: List<JSONObject>) {
        val visible = noteIds(notes)
        ids = if (ids == visible) emptySet() else visible
    }

    fun keepVisible(notes: List<JSONObject>) {
        ids = ids.intersect(noteIds(notes))
    }

    fun takeUndo(): MemoModel.TrashUndo? = undo.also { undo = null }

    private fun noteIds(notes: List<JSONObject>): Set<String> = notes.map { it.getString("id") }.toSet()

    private fun items(targets: List<JSONObject>, selected: JSONObject?): JSONArray = JSONArray(
        targets.map { target ->
            val note = selected?.takeIf { it.optString("id") == target.optString("id") } ?: target
            JSONObject().put("id", note.getString("id")).put("expected_generation", note.getString("generation"))
        },
    )

    suspend fun setDeleted(profile: String, targets: List<JSONObject>, selected: JSONObject?, deleted: Boolean): List<JSONObject> =
        gateway.obj(
            "batch_set_deleted",
            "profile_id" to profile,
            "deleted" to deleted,
            "items" to items(targets, selected),
        ).getJSONArray("results").objects()

    suspend fun purge(profile: String, targets: List<JSONObject>, selected: JSONObject?): List<JSONObject> = gateway.obj(
        "batch_purge",
        "profile_id" to profile,
        "items" to items(targets, selected),
    ).getJSONArray("results").objects()

    fun keepFailures(results: List<JSONObject>) {
        ids = noteIds(results.filterNot { it.optBoolean("ok") })
        selecting = ids.isNotEmpty()
    }

    /** An undo group uses the committed generations returned by core. */
    fun recordUndo(profile: String, saved: List<JSONObject>, failed: Int, deleted: Boolean, merge: Boolean = false) {
        if (saved.isEmpty()) return
        val notes = if (deleted) {
            saved
        } else {
            val previous = undo?.takeIf { merge && it.profile == profile && !it.deleted }?.notes.orEmpty()
            (previous + saved).associateBy { it.getString("id") }.values.toList()
        }
        undo = MemoModel.TrashUndo(profile, notes, ++undoSerial, failed, deleted)
    }
}
