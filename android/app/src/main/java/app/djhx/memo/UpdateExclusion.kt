package app.djhx.memo

/** Short critical sections only. No lock is held across storage, network or Android callbacks. */
internal class UpdateExclusion {
    private var operations = 0
    private var installing = false

    @Synchronized fun beginInstallation(): Boolean {
        if (operations != 0 || installing) return false
        installing = true
        return true
    }

    @Synchronized fun finishInstallation() {
        installing = false
    }

    @Synchronized fun enterStorage(): Boolean {
        if (installing) return false
        operations++
        return true
    }

    @Synchronized fun leaveStorage() {
        check(operations > 0)
        operations--
    }
}
