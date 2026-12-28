package app.pley.android.screens.admin.libraries

import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import app.pley.android.data.ServerAdmin
import app.pley.android.model.FolderKind
import app.pley.android.model.Library
import app.pley.android.model.LibraryCategory
import app.pley.android.model.LibraryKind
import app.pley.android.model.PleyJson
import app.pley.android.model.admin.LibraryChange
import app.pley.android.model.admin.LibraryScan
import app.pley.android.model.admin.NewLibrary
import app.pley.android.model.category
import app.pley.android.screens.admin.AdminDone
import app.pley.android.screens.admin.AdminLoad
import app.pley.android.screens.admin.AdminViewModel
import app.pley.android.screens.admin.folders.FolderBrowser
import app.pley.android.screens.admin.valueOrNull
import app.pley.android.screens.screensGraph
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.ListSerializer

/** A library's page: the library and its scan; for a new one, neither. */
data class LibraryPage(val library: Library?, val scan: LibraryScan?) {
    /** A scan of it is queued or running. */
    val scanning: Boolean get() = library?.scanning == true || scan?.running == true
}

/** What the library form holds: what is typed and picked, not saved yet. */
data class LibraryForm(
    val name: String = "",
    val kind: LibraryKind = LibraryKind.Movies,
    val paths: List<String> = emptyList(),
    /**
     * The types chosen for a mixed library's folders, by path: the others
     * are Automatic. `null` for a library of one kind, which has none.
     */
    val chosenKinds: Map<String, FolderKind>? = null,
    /** Pley makes the library's collections from TMDB: a switch only a library that holds films ([holdsFilms]) shows. */
    val tmdbCollections: Boolean = true,
    /** Saving was tried without a folder: said before anything is sent, as the web does. */
    val noFolder: Boolean = false,
) {
    val mixed: Boolean get() = chosenKinds != null

    /** What the library is, or becomes once saved. */
    val category: LibraryCategory get() = if (mixed) LibraryCategory.Mixed else kind.category

    /** TMDB groups films: those of a film library, or a mixed one. */
    val holdsFilms: Boolean get() = mixed || kind == LibraryKind.Movies

    /** Whether Pley makes its collections, as sent: a library without films keeps the server's default. */
    val makesCollections: Boolean get() = tmdbCollections || !holdsFilms

    /** The type of the mixed library's folder at [path]: Automatic until another is chosen. */
    fun folderKind(path: String): FolderKind = chosenKinds?.get(path) ?: FolderKind.Auto

    /** Each folder's type in the order of [paths], as the server takes them; `null` for a library of one kind. */
    val folderKinds: List<FolderKind>? get() = if (mixed) paths.map(::folderKind) else null

    companion object {
        /** The form of [library] as saved. */
        fun of(library: Library): LibraryForm = LibraryForm(
            name = library.name,
            kind = library.kind,
            paths = library.paths,
            chosenKinds = if (library.mixed == true) library.paths.zip(library.folderKinds).toMap() else null,
            tmdbCollections = library.tmdbCollections,
        )
    }
}

/**
 * A library's page of Settings → Libraries, or a new one's
 * (apps/web/src/pages/settings/LibraryFormModal.tsx): its kind (for a new
 * one), name and folders, picked on the server ([folders]) or typed, with
 * a type each in a mixed library, sent together; its scans; and deleting
 * it. [libraryId] is `null` for a new one.
 */
class LibraryAdminViewModel(admin: ServerAdmin, private val libraryId: Long?) : AdminViewModel(admin) {
    val page = resource {
        val id = libraryId ?: return@resource LibraryPage(null, null)
        coroutineScope {
            val library = async { get(Library.serializer(), listOf("api", "libraries", id)) }
            val scans = async { readScans() }
            LibraryPage(library.await(), LibraryAdmin.scanOf(id, scans.await()))
        }
    }

    private val formNow = MutableStateFlow(if (libraryId == null) LibraryForm() else null)

    /** The form, from the library as first read; `null` until then. Reading it again later leaves what is typed alone. */
    val form: StateFlow<LibraryForm?> = formNow.asStateFlow()

    /** Picking a folder on the server. */
    val folders = FolderBrowser(viewModelScope, admin::api)

    private val done = Channel<Unit>(Channel.CONFLATED)

    /** The library was made, saved or deleted: the page closes. */
    val finished: Flow<Unit> = done.receiveAsFlow()

    val isNew: Boolean get() = libraryId == null

    private val mixesNow = MutableStateFlow(true)

    /**
     * Whether a new library can be a mixed one: an older server, whose
     * libraries don't say whether they are, would make a TV library of it.
     */
    val mixes: StateFlow<Boolean> = mixesNow.asStateFlow()

    init {
        if (libraryId == null) {
            viewModelScope.launch {
                try {
                    mixesNow.value = admin.api().get(ListSerializer(Library.serializer()), LibraryAdmin.LIBRARIES).none { it.mixed == null }
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    // Saving says what is wrong.
                }
            }
        } else {
            viewModelScope.launch {
                val first = page.state.first { it is AdminLoad.Ready } as AdminLoad.Ready
                val library = first.value.library ?: return@launch
                if (formNow.value == null) formNow.value = LibraryForm.of(library)
            }
        }
    }

    fun setName(name: String) = edit { it.copy(name = name) }

    /** What a new library holds; a library's kind stays what it was made as. A mixed one is made as a TV library. */
    fun setCategory(category: LibraryCategory) {
        if (!isNew) return
        edit { form ->
            when (category) {
                form.category -> form
                LibraryCategory.Mixed -> form.copy(kind = LibraryKind.Shows, chosenKinds = emptyMap())
                else -> form.copy(kind = LibraryKind.entries.first { it.category == category }, chosenKinds = null)
            }
        }
    }

    /**
     * A film or TV library can be made a mixed one, where the server has
     * them. One saved as mixed stays it: the server doesn't turn it back.
     */
    fun canMix(library: Library?): Boolean =
        library?.mixed == false && (library.kind == LibraryKind.Movies || library.kind == LibraryKind.Shows)

    /** Makes a film or TV library a mixed one once saved: its folders keep its type until another is chosen. */
    fun setMixed(on: Boolean) = edit { form ->
        val kind = if (form.kind == LibraryKind.Movies) FolderKind.Movies else FolderKind.Shows
        when (on) {
            form.mixed -> form
            true -> form.copy(chosenKinds = form.paths.associateWith { kind })
            false -> form.copy(chosenKinds = null)
        }
    }

    /** The type of a mixed library's folder at [path]. */
    fun setFolderKind(path: String, kind: FolderKind) = edit { form ->
        if (form.chosenKinds == null) form else form.copy(chosenKinds = form.chosenKinds + (path to kind))
    }

    /** Adds [path] (picked or typed), once. */
    fun addPath(path: String) {
        val trimmed = path.trim()
        if (trimmed.isEmpty()) return
        edit { if (trimmed in it.paths) it else it.copy(paths = it.paths + trimmed, noFolder = false) }
    }

    fun removePath(path: String) = edit { it.copy(paths = it.paths - path, chosenKinds = it.chosenKinds?.minus(path)) }

    /** Whether Pley makes the library's collections from TMDB. */
    fun setTmdbCollections(on: Boolean) = edit { it.copy(tmdbCollections = on) }

    /** The form differs from the library as saved (a new one's always can be sent). */
    fun changed(form: LibraryForm, library: Library?): Boolean =
        library == null ||
            form.name.trim() != library.name ||
            form.paths != library.paths ||
            form.folderKinds != LibraryForm.of(library).folderKinds ||
            form.makesCollections != library.tmdbCollections

    /**
     * Saving [form] turns the library's collections from TMDB off, which
     * removes them, edits and all: the page asks before it [save]s.
     */
    fun asksFirst(form: LibraryForm, library: Library?): Boolean =
        library?.tmdbCollections == true && !form.makesCollections

    /**
     * Makes the library, or saves its name, folders and collections from
     * TMDB; a name left empty is the kind's [defaultName], as the web does.
     * Without a folder, nothing is sent and the form says so. A mixed
     * library's folders always go with their types: without them, the
     * server reads each as its old one, or as Automatic.
     */
    fun save(defaultName: String) {
        val form = formNow.value ?: return
        if (form.paths.isEmpty()) {
            formNow.value = form.copy(noFolder = true)
            return
        }
        val name = form.name.trim().ifEmpty { defaultName }
        var ok = false
        val close: () -> Unit = { if (ok) done.trySend(Unit) }
        if (libraryId == null) {
            change(said = AdminDone(LibraryAdmin.ADDED, listOf(name)), after = close) {
                val made = NewLibrary(name, form.kind, form.paths, form.makesCollections, form.folderKinds)
                val body = PleyJson.encodeToJsonElement(NewLibrary.serializer(), made)
                send("POST", Library.serializer(), LibraryAdmin.LIBRARIES, body)
                ok = true
            }
        } else {
            change(said = AdminDone(LibraryAdmin.UPDATED), after = close) {
                // Sent only when it changes: turning it on reads the library's metadata again.
                val saved = page.state.value.valueOrNull?.library?.tmdbCollections
                val tmdbCollections = form.makesCollections.takeIf { it != saved }
                val body = PleyJson.encodeToJsonElement(LibraryChange.serializer(), LibraryChange(name, form.paths, form.folderKinds, tmdbCollections))
                send("PATCH", Library.serializer(), listOf("api", "libraries", libraryId), body)
                ok = true
            }
        }
    }

    /** Scans the library; [force] probes every file again and refreshes the metadata. */
    fun scan(force: Boolean) {
        val library = page.state.value.valueOrNull?.library ?: return
        change(
            said = AdminDone(if (force) LibraryAdmin.RESCAN_STARTED else LibraryAdmin.SCAN_STARTED, listOf(library.name)),
            after = page::reload,
        ) { scanLibrary(library.id, force) }
    }

    /** Deletes the library (asked first): its items and watch history go, its files stay. */
    fun delete() {
        val library = page.state.value.valueOrNull?.library ?: return
        var ok = false
        val close: () -> Unit = { if (ok) done.trySend(Unit) }
        change(said = AdminDone(LibraryAdmin.DELETED, listOf(library.name)), after = close) {
            call("DELETE", listOf("api", "libraries", library.id))
            ok = true
        }
    }

    /** Reads the library and its scan again every few seconds while it is scanned; run it while the page is on screen. */
    suspend fun watchScans() {
        while (true) {
            delay(LibraryAdmin.SCAN_POLL_MS)
            if (!lost.value && page.state.value.valueOrNull?.scanning == true) page.reload()
        }
    }

    private fun edit(change: (LibraryForm) -> LibraryForm) {
        formNow.value = formNow.value?.let(change)
    }

    companion object {
        /** The page of the library [id] names; `null` or anything but a library's id: a new one. */
        fun factory(id: String?): ViewModelProvider.Factory = viewModelFactory {
            initializer { LibraryAdminViewModel(screensGraph().data.admin, id?.toLongOrNull()) }
        }
    }
}
