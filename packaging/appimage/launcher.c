/* Lanceur de chaque programme de l'AppImage.
 *
 * Les chemins `/nix/store/…` du paquet sont réécrits en `/proc/self/fd/99/…` : chaque
 * processus a donc besoin que son descripteur 99 désigne le dossier `nix` de l'AppImage.
 * Beaucoup de programmes ferment leurs descripteurs avant d'en lancer un autre. Ce lanceur
 * prend donc la place de chaque exécutable et rouvre le dossier. Le vrai programme est
 * rangé à côté, sous le nom `.<nom>-relocated`.
 *
 * Un binaire est chargé ici même, sans `execve` : `/proc/self/exe` désigne alors toujours
 * le lanceur. Firefox, qui se relance par ce chemin, retrouve ainsi ses bibliothèques. Le
 * chargement suit celui du noyau : le programme et son chargeur dynamique en mémoire, la
 * pile d'origine conservée, et le vecteur auxiliaire corrigé. */
#define _GNU_SOURCE
#include <elf.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <link.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/rseq.h>
#include <sys/syscall.h>
#include <unistd.h>

#define STORE_FD 99
#define MARKER "/.scriptor-store"
#define SUFFIX "-relocated"
#define PAGE ((uintptr_t)4096)
#define MAX_HEADERS 64

struct image {
    uintptr_t base;
    uintptr_t entry;
    uintptr_t headers;
    size_t header_count;
    char interpreter[PATH_MAX];
};

static _Noreturn void fail(const char *what) {
    fprintf(stderr, "scriptor : %s : %s\n", what, strerror(errno));
    _exit(127);
}

static uintptr_t page_down(uintptr_t address) { return address & ~(PAGE - 1); }
static uintptr_t page_up(uintptr_t address) { return page_down(address + PAGE - 1); }

/* Remonte depuis `path` jusqu'au dossier qui contient le repère, et l'ouvre. */
static int open_store(const char *path) {
    char directory[PATH_MAX + sizeof MARKER];
    strcpy(directory, path);
    for (char *slash; (slash = strrchr(directory, '/')) != NULL;) {
        strcpy(slash, MARKER);
        if (access(directory, F_OK) == 0) {
            *slash = '\0';
            return open(directory, O_PATH | O_DIRECTORY);
        }
        *slash = '\0';
    }
    return -1;
}

static void read_at(int file, void *target, size_t size, off_t offset, const char *path) {
    if (pread(file, target, size, offset) != (ssize_t)size) fail(path);
}

static void map(uintptr_t start, uintptr_t end, int protection, int flags, int file, off_t offset,
                const char *path) {
    if (end > start && mmap((void *)start, end - start, protection, MAP_PRIVATE | MAP_FIXED | flags,
                            file, offset) == MAP_FAILED)
        fail(path);
}

static void load_segment(const Elf64_Phdr *segment, uintptr_t base, int file, const char *path) {
    int protection = (segment->p_flags & PF_R ? PROT_READ : 0) |
                     (segment->p_flags & PF_W ? PROT_WRITE : 0) |
                     (segment->p_flags & PF_X ? PROT_EXEC : 0);
    uintptr_t start = base + segment->p_vaddr;
    uintptr_t file_end = start + segment->p_filesz;
    uintptr_t end = page_up(start + segment->p_memsz);
    map(page_down(start), page_up(file_end), protection, 0, file,
        (off_t)page_down(segment->p_offset), path);
    if (segment->p_memsz > segment->p_filesz) {
        if (segment->p_flags & PF_W) memset((void *)file_end, 0, page_up(file_end) - file_end);
        map(page_up(file_end), end, protection, MAP_ANONYMOUS, -1, 0, path);
    }
}

static struct image load(int file, const char *path) {
    struct image image = {0};
    Elf64_Ehdr header;
    Elf64_Phdr segments[MAX_HEADERS];
    read_at(file, &header, sizeof header, 0, path);
    if (header.e_phnum > MAX_HEADERS) {
        errno = ENOEXEC;
        fail(path);
    }
    read_at(file, segments, header.e_phnum * sizeof *segments, (off_t)header.e_phoff, path);

    uintptr_t low = UINTPTR_MAX, high = 0;
    for (size_t i = 0; i < header.e_phnum; i++) {
        const Elf64_Phdr *segment = &segments[i];
        if (segment->p_type == PT_INTERP) {
            if (segment->p_filesz > sizeof image.interpreter) fail(path);
            read_at(file, image.interpreter, segment->p_filesz, (off_t)segment->p_offset, path);
        }
        if (segment->p_type != PT_LOAD) continue;
        if (page_down(segment->p_vaddr) < low) low = page_down(segment->p_vaddr);
        if (segment->p_vaddr + segment->p_memsz > high) high = segment->p_vaddr + segment->p_memsz;
    }
    /* Réserve toute la place d'un coup. Un binaire à adresse fixe ne peut pas être déplacé. */
    int fixed = header.e_type == ET_EXEC ? MAP_FIXED_NOREPLACE : 0;
    void *space = mmap((void *)(fixed ? low : 0), page_up(high) - low, PROT_NONE,
                       MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE | fixed, -1, 0);
    if (space == MAP_FAILED) fail(path);
    image.base = (uintptr_t)space - low;
    image.entry = image.base + header.e_entry;
    image.header_count = header.e_phnum;
    for (size_t i = 0; i < header.e_phnum; i++) {
        const Elf64_Phdr *segment = &segments[i];
        if (segment->p_type != PT_LOAD) continue;
        load_segment(segment, image.base, file, path);
        if (header.e_phoff >= segment->p_offset &&
            header.e_phoff < segment->p_offset + segment->p_filesz)
            image.headers = image.base + segment->p_vaddr + header.e_phoff - segment->p_offset;
    }
    return image;
}

static void set_auxiliary(char **argv, const struct image *program, uintptr_t loader_base) {
    char **cursor = argv;
    while (*cursor++ != NULL) {}
    while (*cursor++ != NULL) {}
    for (ElfW(auxv_t) *entry = (ElfW(auxv_t) *)cursor; entry->a_type != AT_NULL; entry++) {
        if (entry->a_type == AT_PHDR) entry->a_un.a_val = program->headers;
        if (entry->a_type == AT_PHNUM) entry->a_un.a_val = program->header_count;
        if (entry->a_type == AT_ENTRY) entry->a_un.a_val = program->entry;
        if (entry->a_type == AT_BASE) entry->a_un.a_val = loader_base;
    }
}

/* Le programme enregistre sa propre zone `rseq` : celle du lanceur doit d'abord partir. */
static void forget_rseq(void) {
    if (__rseq_size == 0) return;
    char *area = (char *)__builtin_thread_pointer() + __rseq_offset;
    for (unsigned size = 32; size <= 256; size += 32)
        if (syscall(SYS_rseq, area, size, RSEQ_FLAG_UNREGISTER, RSEQ_SIG) == 0) return;
}

int main(int argc, char **argv) {
    (void)argc;
    char self[PATH_MAX];
    ssize_t length = readlink("/proc/self/exe", self, sizeof self - 1);
    if (length < 0) fail("/proc/self/exe");
    self[length] = '\0';

    int store = open_store(self);
    if (store < 0) fail(self);
    if (store != STORE_FD && (dup2(store, STORE_FD) < 0 || close(store) < 0)) fail(self);

    char *name = strrchr(self, '/') + 1;
    char target[PATH_MAX + sizeof "." SUFFIX];
    snprintf(target, sizeof target, "%.*s.%s" SUFFIX, (int)(name - self), self, name);
    int file = open(target, O_RDONLY | O_CLOEXEC);
    if (file < 0) fail(target);
    char magic[SELFMAG];
    read_at(file, magic, sizeof magic, 0, target);
    if (memcmp(magic, ELFMAG, SELFMAG) != 0) {
        execv(target, argv);
        fail(target);
    }

    struct image program = load(file, target);
    close(file);
    int loader_file = open(program.interpreter, O_RDONLY | O_CLOEXEC);
    if (loader_file < 0) fail(program.interpreter);
    struct image loader = load(loader_file, program.interpreter);
    close(loader_file);

    set_auxiliary(argv, &program, loader.base);
    forget_rseq();
    /* La pile telle que le noyau l'a donnée : elle commence par le nombre d'arguments. */
    __asm__ volatile("mov %0, %%rsp\n\txor %%edx, %%edx\n\txor %%ebp, %%ebp\n\tjmp *%1"
                     :
                     : "D"((uintptr_t)argv - sizeof(long)), "S"(loader.entry)
                     : "memory", "rdx");
    __builtin_unreachable();
}
