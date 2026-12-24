package io.github.docfaizal.fenrirstorage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StorageIndexTest {
    @Test fun normalizesRelativePathAndEscapesLikeWildcards() {
        val query = indexQuery("  DCIM/Ä_100%\\Test  ")
        assertEquals("dcim/ä_100%\\test", query.term)
        assertEquals("dcim/ä\\_100\\%\\\\test%", query.prefix)
    }

    @Test fun startsSubstringFallbackOnlyAfterThreeCodePoints() {
        assertFalse(indexQuery("🤖🚀").allowsContains)
        assertTrue(indexQuery("🤖🚀a").allowsContains)
    }
}
