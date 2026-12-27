// 以动态链接器的加载实例定位 libfuse_jni.so，再读取完整文件与调试符号

use crate::platform::gnu_debugdata;
use std::ffi::{CStr, c_void};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::mem::size_of;
use std::ops::Range;
use std::sync::OnceLock;

const ZIP_LOCAL_HEADER_MAGIC: u32 = 0x04034b50;
const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_REL: u32 = 9;
const SHT_DYNSYM: u32 = 11;
const SHN_UNDEF: u16 = 0;
const SHN_LORESERVE: u16 = 0xff00;
const SHN_HIRESERVE: u16 = 0xffff;
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const R_AARCH64_GLOB_DAT: u32 = 1025;
const R_AARCH64_JUMP_SLOT: u32 = 1026;

#[repr(C)]
#[derive(Clone, Copy)]
struct Elf64Ehdr {
    e_ident: [u8; 16],
    e_type: u16,
    e_machine: u16,
    e_version: u32,
    e_entry: u64,
    e_phoff: u64,
    e_shoff: u64,
    e_flags: u32,
    e_ehsize: u16,
    e_phentsize: u16,
    e_phnum: u16,
    e_shentsize: u16,
    e_shnum: u16,
    e_shstrndx: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Elf64Shdr {
    sh_name: u32,
    sh_type: u32,
    sh_flags: u64,
    sh_addr: u64,
    sh_offset: u64,
    sh_size: u64,
    sh_link: u32,
    sh_info: u32,
    sh_addralign: u64,
    sh_entsize: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Elf64Sym {
    st_name: u32,
    st_info: u8,
    st_other: u8,
    st_shndx: u16,
    st_value: u64,
    st_size: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Elf64Rela {
    r_offset: u64,
    r_info: u64,
    r_addend: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Elf64Rel {
    r_offset: u64,
    r_info: u64,
}

const PT_LOAD: u32 = 1;
const PF_X: u32 = 1;

pub struct FuseJniImage {
    pub load_bias: usize,
    image: Vec<u8>,
    segments: Vec<LoadedSegment>,
    debug_image: OnceLock<Option<Vec<u8>>>,
}

impl FuseJniImage {
    pub fn locate() -> Option<Self> {
        let module = find_loaded_module()?;
        let mappings = read_mappings()?;
        let mapping = mappings
            .iter()
            .find(|mapping| (mapping.start..mapping.end).contains(&module.header_address))?;
        let image = read_loaded_module_image(mapping, module.header_address)?;
        parse_ehdr(&image)?;
        Some(Self {
            load_bias: module.load_bias,
            image,
            segments: module.segments,
            debug_image: OnceLock::new(),
        })
    }

    pub fn find_symbol(&self, name: &[u8]) -> Option<usize> {
        let address = self.lookup_symbol(name)?;
        self.segments
            .iter()
            .any(|segment| segment.is_executable && segment.range.contains(&address))
            .then_some(address)
    }

    fn lookup_symbol(&self, name: &[u8]) -> Option<usize> {
        let ehdr = parse_ehdr(&self.image)?;
        if let Some(addr) = lookup_in_image(&self.image, &ehdr, self.load_bias, name, true) {
            return Some(addr);
        }
        if let Some(addr) = lookup_in_image(&self.image, &ehdr, self.load_bias, name, false) {
            return Some(addr);
        }
        let debug_image = self.debug_image.get_or_init(|| {
            let shstr = section_bytes(&self.image, &ehdr, ehdr.e_shstrndx as usize)?;
            for i in 0..ehdr.e_shnum as usize {
                let shdr = section_header(&self.image, &ehdr, i)?;
                if shdr.sh_type == SHT_PROGBITS
                    && section_name_is(shstr, shdr.sh_name, b".gnu_debugdata")
                {
                    let zipped = section_bytes_by_header(&self.image, &shdr)?;
                    return gnu_debugdata::decompress(zipped);
                }
            }
            None
        });
        if let Some(unpacked) = debug_image.as_deref()
            && let Some(debug_ehdr) = parse_ehdr(unpacked)
        {
            return lookup_in_image(unpacked, &debug_ehdr, self.load_bias, name, false);
        }
        None
    }

    pub fn find_plt_slots(&self, name: &[u8]) -> Vec<usize> {
        let Some(ehdr) = parse_ehdr(&self.image) else {
            return Vec::new();
        };
        let mut slots = Vec::new();
        for i in 0..ehdr.e_shnum as usize {
            let Some(reloc) = section_header(&self.image, &ehdr, i) else {
                continue;
            };
            let is_rela =
                reloc.sh_type == SHT_RELA && reloc.sh_entsize as usize == size_of::<Elf64Rela>();
            let is_rel =
                reloc.sh_type == SHT_REL && reloc.sh_entsize as usize == size_of::<Elf64Rel>();
            if !is_rela && !is_rel {
                continue;
            }
            if reloc.sh_link >= ehdr.e_shnum as u32 {
                continue;
            }
            let Some(symtab) = section_header(&self.image, &ehdr, reloc.sh_link as usize) else {
                continue;
            };
            if symtab.sh_entsize as usize != size_of::<Elf64Sym>()
                || symtab.sh_link >= ehdr.e_shnum as u32
            {
                continue;
            }
            let Some(strtab_header) = section_header(&self.image, &ehdr, symtab.sh_link as usize)
            else {
                continue;
            };
            if strtab_header.sh_type != SHT_STRTAB {
                continue;
            }
            let Some(strtab) = section_bytes_by_header(&self.image, &strtab_header) else {
                continue;
            };
            let count = (reloc.sh_size / reloc.sh_entsize) as usize;
            for idx in 0..count {
                let off = reloc.sh_offset as usize + idx * reloc.sh_entsize as usize;
                let (r_offset, r_info) = if is_rela {
                    let Some(rela) = read_struct::<Elf64Rela>(&self.image, off) else {
                        continue;
                    };
                    (rela.r_offset, rela.r_info)
                } else {
                    let Some(rel) = read_struct::<Elf64Rel>(&self.image, off) else {
                        continue;
                    };
                    (rel.r_offset, rel.r_info)
                };
                let rel_type = (r_info & 0xffff_ffff) as u32;
                if rel_type != R_AARCH64_JUMP_SLOT && rel_type != R_AARCH64_GLOB_DAT {
                    continue;
                }
                let sym_idx = (r_info >> 32) as usize;
                let sym_off = symtab.sh_offset as usize + sym_idx * size_of::<Elf64Sym>();
                let Some(sym) = read_struct::<Elf64Sym>(&self.image, sym_off) else {
                    continue;
                };
                let Some(sym_name) = read_c_bytes(strtab, sym.st_name as usize) else {
                    continue;
                };
                if sym_name == name
                    && let Some(address) = self.load_bias.checked_add(r_offset as usize)
                    && self.segments.iter().any(|segment| {
                        segment.range.contains(&address)
                            && address
                                .checked_add(size_of::<usize>())
                                .is_some_and(|end| end <= segment.range.end)
                    })
                {
                    slots.push(address);
                }
            }
        }
        slots.sort_unstable();
        slots.dedup();
        slots
    }
}

struct Mapping {
    start: usize,
    end: usize,
    offset: usize,
    path: String,
}

struct LoadedSegment {
    range: Range<usize>,
    is_executable: bool,
}

struct LoadedModule {
    load_bias: usize,
    header_address: usize,
    segments: Vec<LoadedSegment>,
}

fn find_loaded_module() -> Option<LoadedModule> {
    let mut module = None;
    unsafe {
        libc::dl_iterate_phdr(
            Some(find_loaded_module_callback),
            &mut module as *mut Option<LoadedModule> as *mut c_void,
        );
    }
    module
}

unsafe extern "C" fn find_loaded_module_callback(
    info: *mut libc::dl_phdr_info,
    _size: usize,
    data: *mut c_void,
) -> libc::c_int {
    let info = unsafe { &*info };
    if info.dlpi_name.is_null() || info.dlpi_phdr.is_null() {
        return 0;
    }
    let name = unsafe { CStr::from_ptr(info.dlpi_name) }.to_bytes();
    if !name.ends_with(b"/libfuse_jni.so") && name != b"libfuse_jni.so" {
        return 0;
    }
    let phdrs = unsafe { std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize) };
    let Some(header) = phdrs.iter().find(|phdr| {
        phdr.p_type == PT_LOAD
            && phdr.p_offset == 0
            && phdr.p_filesz >= size_of::<Elf64Ehdr>() as u64
    }) else {
        return 0;
    };
    let load_bias = info.dlpi_addr as usize;
    let Some(header_address) = load_bias.checked_add(header.p_vaddr as usize) else {
        return 0;
    };
    let mut segments = Vec::new();
    for phdr in phdrs.iter().filter(|phdr| phdr.p_type == PT_LOAD) {
        let Some(start) = load_bias.checked_add(phdr.p_vaddr as usize) else {
            return 0;
        };
        let Some(end) = start.checked_add(phdr.p_memsz as usize) else {
            return 0;
        };
        segments.push(LoadedSegment {
            range: start..end,
            is_executable: phdr.p_flags & PF_X != 0,
        });
    }
    let module = unsafe { &mut *(data as *mut Option<LoadedModule>) };
    *module = Some(LoadedModule {
        load_bias,
        header_address,
        segments,
    });
    1
}

fn read_loaded_module_image(mapping: &Mapping, header_address: usize) -> Option<Vec<u8>> {
    if mapping.path.ends_with("/libfuse_jni.so") {
        return std::fs::read(&mapping.path).ok();
    }
    if !mapping.path.ends_with(".apk") {
        return None;
    }
    // APK 的普通文件映射和 linker 映射可能并存，按已加载 ELF 头的地址选择条目。
    let entry_offset = mapping.offset.checked_add(header_address - mapping.start)?;
    let (entry_name, entry_size, entry_offset) = read_zip_entry_at(&mapping.path, entry_offset)?;
    if !entry_name.ends_with("/libfuse_jni.so") {
        return None;
    }
    let mut file = File::open(&mapping.path).ok()?;
    file.seek(SeekFrom::Start(entry_offset as u64)).ok()?;
    let mut image = vec![0u8; entry_size];
    file.read_exact(&mut image).ok()?;
    Some(image)
}

fn read_mappings() -> Option<Vec<Mapping>> {
    let content = std::fs::read_to_string("/proc/self/maps").ok()?;
    let mut out = Vec::new();
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let range = parts.next()?;
        let _perms = parts.next()?;
        let offset_str = parts.next()?;
        let _dev = parts.next()?;
        let _inode = parts.next()?;
        let Some(path) = parts.next() else {
            continue;
        };
        let dash = range.find('-')?;
        let start = usize::from_str_radix(&range[..dash], 16).ok()?;
        let end = usize::from_str_radix(&range[dash + 1..], 16).ok()?;
        let offset = usize::from_str_radix(offset_str, 16).ok()?;
        out.push(Mapping {
            start,
            end,
            offset,
            path: path.to_string(),
        });
    }
    Some(out)
}

fn read_zip_entry_at(path: &str, map_offset: usize) -> Option<(String, usize, usize)> {
    let mut file = File::open(path).ok()?;
    let probe_start = map_offset.saturating_sub(65536);
    let window_len = map_offset - probe_start;
    if window_len < 30 {
        return None;
    }
    file.seek(SeekFrom::Start(probe_start as u64)).ok()?;
    let mut window = vec![0u8; window_len];
    file.read_exact(&mut window).ok()?;
    for (probe, header) in window.windows(30).enumerate() {
        if u32_le(header, 0) != ZIP_LOCAL_HEADER_MAGIC {
            continue;
        }
        let method = u16_le(header, 8);
        let compressed = u32_le(header, 18) as usize;
        let uncompressed = u32_le(header, 22) as usize;
        let name_len = u16_le(header, 26) as usize;
        let extra_len = u16_le(header, 28) as usize;
        let data_offset = probe + 30 + name_len + extra_len;
        if data_offset != window_len || name_len == 0 || name_len > 512 {
            continue;
        }
        let name_start = probe + 30;
        let name = window.get(name_start..name_start + name_len)?;
        if method != 0 || compressed != uncompressed || uncompressed == 0 {
            return None;
        }
        return Some((
            std::str::from_utf8(name).ok()?.to_string(),
            uncompressed,
            map_offset,
        ));
    }
    None
}

fn lookup_in_image(
    image: &[u8],
    ehdr: &Elf64Ehdr,
    load_bias: usize,
    name: &[u8],
    dyn_only: bool,
) -> Option<usize> {
    let target_type = if dyn_only { SHT_DYNSYM } else { SHT_SYMTAB };
    for i in 0..ehdr.e_shnum as usize {
        let shdr = section_header(image, ehdr, i)?;
        if shdr.sh_type != target_type || shdr.sh_entsize as usize != size_of::<Elf64Sym>() {
            continue;
        }
        if shdr.sh_link >= ehdr.e_shnum as u32 {
            continue;
        }
        let strtab = section_bytes(image, ehdr, shdr.sh_link as usize)?;
        let count = (shdr.sh_size / shdr.sh_entsize) as usize;
        for idx in 0..count {
            let off = shdr.sh_offset as usize + idx * size_of::<Elf64Sym>();
            let sym = read_struct::<Elf64Sym>(image, off)?;
            if sym.st_name == 0 || sym.st_value == 0 || !is_export_symbol(sym.st_shndx) {
                continue;
            }
            let Some(sym_name) = read_c_bytes(strtab, sym.st_name as usize) else {
                continue;
            };
            if sym_name == name {
                return load_bias.checked_add(sym.st_value as usize);
            }
        }
    }
    None
}

fn parse_ehdr(image: &[u8]) -> Option<Elf64Ehdr> {
    let ehdr = read_struct::<Elf64Ehdr>(image, 0)?;
    if ehdr.e_ident[..4] != ELF_MAGIC {
        return None;
    }
    Some(ehdr)
}

fn section_header(image: &[u8], ehdr: &Elf64Ehdr, idx: usize) -> Option<Elf64Shdr> {
    if idx >= ehdr.e_shnum as usize {
        return None;
    }
    let off = ehdr.e_shoff as usize + idx * ehdr.e_shentsize as usize;
    read_struct::<Elf64Shdr>(image, off)
}

fn section_bytes<'a>(image: &'a [u8], ehdr: &Elf64Ehdr, idx: usize) -> Option<&'a [u8]> {
    let sh = section_header(image, ehdr, idx)?;
    section_bytes_by_header(image, &sh)
}

fn section_bytes_by_header<'a>(image: &'a [u8], sh: &Elf64Shdr) -> Option<&'a [u8]> {
    let start = sh.sh_offset as usize;
    let end = start.checked_add(sh.sh_size as usize)?;
    image.get(start..end)
}

fn section_name_is(shstr: &[u8], name_off: u32, expected: &[u8]) -> bool {
    matches!(read_c_bytes(shstr, name_off as usize), Some(name) if name == expected)
}

fn read_struct<T: Copy>(image: &[u8], offset: usize) -> Option<T> {
    let end = offset.checked_add(size_of::<T>())?;
    if end > image.len() {
        return None;
    }
    let ptr = image[offset..end].as_ptr() as *const T;
    Some(unsafe { std::ptr::read_unaligned(ptr) })
}

fn read_c_bytes(buf: &[u8], offset: usize) -> Option<&[u8]> {
    if offset >= buf.len() {
        return None;
    }
    let tail = &buf[offset..];
    let end = tail.iter().position(|&b| b == 0)?;
    Some(&tail[..end])
}

fn is_export_symbol(shndx: u16) -> bool {
    shndx != SHN_UNDEF && !(SHN_LORESERVE..=SHN_HIRESERVE).contains(&shndx)
}

fn u16_le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
