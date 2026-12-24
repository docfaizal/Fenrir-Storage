package io.github.docfaizal.fenrirstorage

import java.nio.file.Files
import java.nio.file.attribute.FileTime
import java.time.Instant
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class StorageFilesTest {
    @get:Rule val temporary = TemporaryFolder()

    @Test fun copyPreservesHierarchyBytesAndModificationTime() {
        val root = temporary.newFolder().toPath()
        val source = Files.createDirectory(root.resolve("source"))
        val empty = Files.createDirectory(source.resolve("empty"))
        val destination = Files.createDirectory(root.resolve("destination"))
        val original = source.resolve("image.jpg")
        val bytes = ByteArray(750_000) { it.toByte() }
        val stamp = FileTime.from(Instant.parse("2025-09-07T08:09:10.123456789Z"))
        Files.write(original, bytes)
        Files.setLastModifiedTime(original, stamp)
        Files.setLastModifiedTime(empty, stamp)
        Files.setLastModifiedTime(source, stamp)

        StorageFiles(root).transfer(listOf(StorageEntry(source, true)), destination, move = false)

        val copy = destination.resolve("source/image.jpg")
        assertArrayEquals(bytes, Files.readAllBytes(copy))
        assertTrue(Files.isDirectory(destination.resolve("source/empty")))
        assertEquals(Files.getLastModifiedTime(original), Files.getLastModifiedTime(copy))
        assertEquals(Files.getLastModifiedTime(source), Files.getLastModifiedTime(copy.parent))
        assertEquals(Files.getLastModifiedTime(empty), Files.getLastModifiedTime(copy.parent.resolve("empty")))
    }

    @Test fun protectsExistingTargetsAndOutsidePaths() {
        val root = temporary.newFolder().toPath()
        val destination = Files.createDirectory(root.resolve("destination"))
        val source = root.resolve("a.txt").also { it.toFile().writeText("source") }
        val target = destination.resolve("a.txt").also { it.toFile().writeText("existing") }
        val files = StorageFiles(root)

        assertThrows(IllegalArgumentException::class.java) {
            files.transfer(listOf(StorageEntry(source, false)), destination, move = true)
        }
        assertThrows(IllegalArgumentException::class.java) {
            files.rename(StorageEntry(source, false), "../escape")
        }
        assertThrows(IllegalArgumentException::class.java) { files.checked(root.resolve("../outside")) }
        assertEquals("existing", target.toFile().readText())
        assertEquals("source", source.toFile().readText())
    }

    @Test fun movesRenamesAndDeletesOnlySelectedFixtures() {
        val root = temporary.newFolder().toPath()
        val source = root.resolve("a.txt").also { it.toFile().writeText("fixture") }
        val other = root.resolve("b.txt").also { it.toFile().writeText("keep") }
        val destination = Files.createDirectory(root.resolve("destination"))
        val files = StorageFiles(root)
        files.transfer(listOf(StorageEntry(source, false)), destination, move = true)
        assertFalse(Files.exists(source))
        files.rename(StorageEntry(destination.resolve("a.txt"), false), "renamed.txt")
        val renamed = destination.resolve("renamed.txt")
        assertEquals("fixture", renamed.toFile().readText())
        files.delete(listOf(StorageEntry(renamed, false)))
        assertFalse(Files.exists(renamed))
        assertEquals("keep", other.toFile().readText())
    }

    @Test fun refusesSymbolicLinkTraversal() {
        val root = temporary.newFolder().toPath()
        val outside = temporary.newFolder().toPath()
        val link = Files.createSymbolicLink(root.resolve("outside"), outside)
        assertThrows(IllegalArgumentException::class.java) {
            StorageFiles(root).checked(link.resolve("file.txt"))
        }
    }

    @Test fun findsNoMediaMarkerOnlyWithinTheSelectedStorageRoot() {
        val root = temporary.newFolder().toPath()
        val folder = Files.createDirectories(root.resolve("DCIM/Camera"))
        Files.createFile(root.parent.resolve(".nomedia"))
        assertNull(noMediaMarker(root, folder))
        val marker = Files.createFile(root.resolve("DCIM/.nomedia"))
        assertEquals(marker, noMediaMarker(root, folder))
    }

    @Test fun scanPlanSkipsExcludedMediaAndDeduplicatesTargets() {
        val root = temporary.newFolder().toPath()
        val visible = Files.createFile(root.resolve("sample.jpg"))
        val excludedFolder = Files.createDirectories(root.resolve("Hidden/Nested"))
        Files.createFile(excludedFolder.parent.resolve(".nomedia"))
        val excluded = Files.createFile(excludedFolder.resolve("sample.jpg"))
        val entries = listOf(visible, excluded, visible).map { StorageEntry(it, false) }
        val plan = planMediaScan(StorageFiles(root), entries)
        assertEquals(listOf(visible), plan.paths)
        assertEquals(1, plan.excluded)
    }
}
