package io.github.docfaizal.fenrirstorage

import java.nio.file.Paths
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DoctorSafetyTest {
    @Test fun manifestNamesKeepUnicodeAndRejectTraversal() {
        assertTrue(validManifestName("DCIM/照片/.hidden.jpg"))
        assertTrue(validManifestName("DCIM/literal\\name.jpg"))
        listOf("", "/outside", "DCIM/../unsafe", "DCIM//empty", "DCIM/./file", "a\u0000b").forEach {
            assertFalse(validManifestName(it))
        }
    }

    @Test fun writesToManagedAppStorageAreExcludedByPathComponents() {
        val root = Paths.get("/storage/emulated/0")
        assertTrue(restricted(root, root.resolve("Android/data/example/file")))
        assertTrue(restricted(root, root.resolve("Android/obb")))
        assertTrue(restricted(root, root.resolve("ANDROID/DATA/example")))
        assertFalse(restricted(root, root.resolve("DCIM/Android/data/example")))
        assertFalse(restricted(root, root.resolve("Android/database")))
    }
}
