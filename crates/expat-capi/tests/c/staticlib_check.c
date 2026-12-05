#include <expat.h>

#include <limits.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_BLOCKS 4096

extern void (*const pyexpat_symbols[])(void);
extern const unsigned pyexpat_symbol_count;

typedef struct {
  void *start;
  size_t size;
} block;

static block blocks[MAX_BLOCKS];
static size_t block_count;
static int stray_pointer;
static int refuse_all;
static void *refuse_realloc_of;

static size_t find_block(const void *pointer) {
  for (size_t i = 0; i < block_count; i++)
    if (blocks[i].start == pointer)
      return i;
  return block_count;
}

static void *XMLCALL tracked_malloc(size_t size) {
  if (refuse_all || block_count == MAX_BLOCKS)
    return NULL;
  size = size ? size : 1;
  void *start = malloc(size);
  if (start != NULL)
    blocks[block_count++] = (block){start, size};
  return start;
}

static void *XMLCALL tracked_realloc(void *pointer, size_t size) {
  if (pointer == NULL)
    return tracked_malloc(size);
  size_t i = find_block(pointer);
  if (i == block_count) {
    stray_pointer = 1;
    return NULL;
  }
  if (refuse_all || pointer == refuse_realloc_of)
    return NULL;
  size = size ? size : 1;
  void *moved = realloc(pointer, size);
  if (moved != NULL)
    blocks[i] = (block){moved, size};
  return moved;
}

static void XMLCALL tracked_free(void *pointer) {
  if (pointer == NULL)
    return;
  size_t i = find_block(pointer);
  if (i == block_count) {
    stray_pointer = 1;
    return;
  }
  free(pointer);
  blocks[i] = blocks[--block_count];
}

static int suite_owns(const void *pointer, size_t len) {
  uintptr_t address = (uintptr_t)pointer;
  for (size_t i = 0; i < block_count; i++) {
    uintptr_t start = (uintptr_t)blocks[i].start;
    if (pointer != NULL && address >= start && address - start < blocks[i].size &&
        len <= blocks[i].size - (address - start))
      return 1;
  }
  return 0;
}

static int fail(const char *what) {
  fprintf(stderr, "staticlib-check: %s\n", what);
  return 1;
}

int main(void) {
  for (unsigned i = 0; i < pyexpat_symbol_count; i++)
    if (pyexpat_symbols[i] == NULL)
      return fail("a pyexpat symbol resolved to NULL");

  static const char document[] = "<root>ok</root>";
  const int length = (int)(sizeof(document) - 1);
  XML_Memory_Handling_Suite suite = {tracked_malloc, tracked_realloc,
                                     tracked_free};
  XML_Parser parser = XML_ParserCreate_MM(NULL, &suite, NULL);
  if (parser == NULL)
    return fail("XML_ParserCreate_MM failed");

  XML_Parser child = XML_ExternalEntityParserCreate(parser, NULL, NULL);
  if (child == NULL || ! suite_owns(XML_GetBuffer(child, 8), 8))
    return fail("external entity parser buffer escaped the suite");
  XML_ParserFree(child);

  refuse_all = 1;
  if (XML_GetBuffer(parser, INT_MAX) != NULL
      || XML_GetErrorCode(parser) != XML_ERROR_NO_MEMORY)
    return fail("a refused maximum request did not fail with NO_MEMORY");
  refuse_all = 0;

  if (! suite_owns(XML_GetBuffer(parser, 0), 1))
    return fail("zero-length request escaped the suite");
  if (! suite_owns(XML_GetBuffer(parser, 8), 8))
    return fail("first request escaped the suite");
  char *buffer = XML_GetBuffer(parser, 4096);
  if (! suite_owns(buffer, 4096))
    return fail("grown buffer escaped the suite");

  refuse_realloc_of = buffer;
  if (XML_GetBuffer(parser, 1 << 20) != NULL
      || XML_GetErrorCode(parser) != XML_ERROR_NO_MEMORY
      || ! suite_owns(buffer, 4096))
    return fail("a refused growth lost or replaced the old buffer");
  refuse_realloc_of = NULL;

  memcpy(buffer, document, (size_t)length);
  if (XML_ParseBuffer(parser, length, XML_TRUE) != XML_STATUS_OK)
    return fail("XML_ParseBuffer rejected the document");
  if (! XML_ParserReset(parser, NULL))
    return fail("XML_ParserReset failed");
  buffer = XML_GetBuffer(parser, length);
  if (! suite_owns(buffer, (size_t)length))
    return fail("buffer after a reset escaped the suite");
  memcpy(buffer, document, (size_t)length);
  if (XML_ParseBuffer(parser, length, XML_TRUE) != XML_STATUS_OK)
    return fail("XML_ParseBuffer after a reset rejected the document");
  XML_ParserFree(parser);

  if (stray_pointer)
    return fail("a pointer the suite did not allocate came back to it");
  if (block_count != 0)
    return fail("blocks left allocated after XML_ParserFree");
  printf("staticlib-check: %u pyexpat symbols linked; input buffer owned by "
         "the supplied suite\n",
         pyexpat_symbol_count);
  return 0;
}
