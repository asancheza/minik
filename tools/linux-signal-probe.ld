/* Keep this Linux fixture within the loader's existing ELF metadata subset. */
SECTIONS { /DISCARD/ : { *(.note.gnu.property) } }
INSERT BEFORE .text;
