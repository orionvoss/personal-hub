package dev.personalhub.shared

import androidx.room.*

@Entity(tableName = "metadata")
data class LocalMeta(@PrimaryKey val key: String, val value: String)
@Entity(tableName = "snapshots", primaryKeys = ["entityType", "id"])
data class StoredSnapshot(val entityType: String, val id: String, val version: Long, val payload: String)
@Entity(tableName = "drafts", primaryKeys = ["contextId", "key"])
data class LocalDraft(val contextId: String, val key: String, val payload: String, val updatedAt: Long)
@Entity(tableName = "requests")
data class FrozenRequest(
    @PrimaryKey val id: String, val clientId: String, val generation: String,
    val path: String, val method: String, val body: String, val state: String = "pending",
    val result: String? = null, val createdAt: Long = System.currentTimeMillis()
)
@Entity(tableName = "query_cache", primaryKeys = ["contextId", "path"])
data class CachedQuery(val contextId: String, val path: String, val payload: String, val storedAt: Long)
@Entity(tableName = "archives")
data class LocalArchive(@PrimaryKey val id: String, val payload: String, val createdAt: Long)

@Dao
interface HubDao {
    @Query("SELECT value FROM metadata WHERE [key]=:key") suspend fun meta(key: String): String?
    @Insert(onConflict = OnConflictStrategy.REPLACE) suspend fun putMeta(value: LocalMeta)
    @Query("DELETE FROM metadata WHERE [key]=:key") suspend fun removeMeta(key: String)
    @Query("SELECT * FROM snapshots ORDER BY entityType,id") suspend fun allSnapshots(): List<StoredSnapshot>
    @Query("SELECT * FROM snapshots WHERE entityType=:type ORDER BY id") suspend fun snapshots(type: String): List<StoredSnapshot>
    @Query("SELECT * FROM snapshots WHERE entityType=:type AND id=:id") suspend fun snapshot(type: String, id: String): StoredSnapshot?
    @Insert(onConflict = OnConflictStrategy.REPLACE) suspend fun putSnapshots(rows: List<StoredSnapshot>)
    @Query("DELETE FROM snapshots") suspend fun clearSnapshots()
    @Insert(onConflict = OnConflictStrategy.REPLACE) suspend fun putDraft(draft: LocalDraft)
    @Query("SELECT * FROM drafts WHERE contextId=:context AND [key]=:key") suspend fun draft(context: String, key: String): LocalDraft?
    @Query("SELECT * FROM drafts ORDER BY updatedAt DESC") suspend fun allDrafts(): List<LocalDraft>
    @Query("DELETE FROM drafts WHERE contextId=:context AND [key]=:key") suspend fun deleteDraft(context: String, key: String)
    @Insert(onConflict = OnConflictStrategy.ABORT) suspend fun insertRequest(request: FrozenRequest)
    @Update suspend fun updateRequest(request: FrozenRequest)
    @Query("SELECT * FROM requests WHERE state='pending' ORDER BY createdAt LIMIT 1") suspend fun pending(): FrozenRequest?
    @Query("SELECT * FROM requests ORDER BY createdAt DESC") suspend fun requests(): List<FrozenRequest>
    @Insert(onConflict = OnConflictStrategy.REPLACE) suspend fun putCache(query: CachedQuery)
    @Query("SELECT * FROM query_cache WHERE contextId=:context AND path=:path") suspend fun cache(context: String, path: String): CachedQuery?
    @Query("SELECT * FROM query_cache WHERE contextId=:context ORDER BY storedAt DESC") suspend fun caches(context: String): List<CachedQuery>
    @Query("DELETE FROM query_cache WHERE contextId=:context AND path=:path") suspend fun deleteCache(context: String, path: String)
    @Query("DELETE FROM query_cache") suspend fun clearCaches()
    @Insert suspend fun archive(value: LocalArchive)
    @Query("SELECT * FROM archives ORDER BY createdAt DESC") suspend fun archives(): List<LocalArchive>
}

@Database(entities = [LocalMeta::class, StoredSnapshot::class, LocalDraft::class, FrozenRequest::class, CachedQuery::class, LocalArchive::class], version = 1, exportSchema = true)
abstract class HubDatabase : RoomDatabase() { abstract fun dao(): HubDao }
