#include <sys/syscall.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <fcntl.h>
#include <unistd.h>
typedef unsigned long u64;
static long call(long n, u64 a, u64 b, u64 c, u64 d, u64 e, u64 f) {
    register u64 r10 __asm__("r10") = d;
    register u64 r8 __asm__("r8") = e;
    register u64 r9 __asm__("r9") = f;
    long result;
    __asm__ volatile("syscall" : "=a"(result) : "a"(n), "D"(a), "S"(b), "d"(c),
                     "r"(r10), "r"(r8), "r"(r9) : "rcx", "r11", "memory");
    return result;
}
#define CHECK(test, code) do { if (!(test)) call(SYS_exit_group, code,0,0,0,0,0); } while (0)
static volatile unsigned char image_pages[3*4096] __attribute__((aligned(4096)));
static void descriptor_checks(long sample, char mode) {
    struct stat stats[3], again, regular;
    for (int fd=0;fd<3;fd++) {
        int pipe=(mode=='i' && fd==0) || (mode=='o' && fd==1);
        int append=mode=='a' && fd==1;
        CHECK(call(SYS_fstat,fd,(u64)&stats[fd],0,0,0,0)==0 &&
              (pipe?S_ISFIFO(stats[fd].st_mode):
               append?S_ISREG(stats[fd].st_mode):S_ISCHR(stats[fd].st_mode)) &&
              stats[fd].st_ino!=0 && stats[fd].st_uid==0 && stats[fd].st_gid==0,206);
        CHECK(call(SYS_newfstatat,fd,(u64)"",(u64)&again,AT_EMPTY_PATH,0,0)==0 &&
              again.st_dev==stats[fd].st_dev && again.st_ino==stats[fd].st_ino &&
              again.st_mode==stats[fd].st_mode,207);
        long actual_flags=call(SYS_fcntl,fd,F_GETFL,0,0,0,0);
        char report[]="linux: fd0 flags=0000\n";
        report[9]='0'+fd;
        for (int digit=0;digit<4;digit++)
            report[17+digit]="0123456789abcdef"[(actual_flags>>((3-digit)*4))&15];
        call(SYS_write,1,(u64)report,sizeof(report)-1,0,0,0);
        CHECK(actual_flags==
              ((pipe?(fd==0?O_RDONLY:O_WRONLY):append?O_WRONLY:O_RDWR)
               | (append?O_APPEND:0)),208);
    }
    if (mode=='u') CHECK(call(SYS_getuid,0,0,0,0,0,0)==1001,209);
    CHECK(call(SYS_fstat,sample,(u64)&regular,0,0,0,0)==0 &&
          S_ISREG(regular.st_mode) && regular.st_size==5003 &&
          regular.st_dev!=stats[0].st_dev &&
          call(SYS_fcntl,sample,F_GETFL,0,0,0,0)==O_RDONLY,210);
    CHECK(call(SYS_fstat,0,1,0,0,0,0)==-14 &&
          call(SYS_fstat,999,(u64)&again,0,0,0,0)==-9 &&
          call(SYS_fcntl,999,F_GETFL,0,0,0,0)==-9 &&
          call(SYS_fcntl,sample,F_SETFL,O_NONBLOCK,0,0,0)==-38,211);
    static const char message[]="linux: actual console/pipe/file objects/owner/access flags OK\n";
    call(SYS_write,1,(u64)message,sizeof(message)-1,0,0,0);
}
static void stack_checks(int guard, int small) {
    u64 limit[2];
    CHECK(call(SYS_prlimit64,0,3,0,(u64)limit,0,0)==0 &&
          limit[0]==(small?65536UL:131072UL) && limit[1]==limit[0],200);
    CHECK(call(SYS_prlimit64,call(SYS_getpid,0,0,0,0,0,0),3,0,(u64)limit,0,0)==0 &&
          call(SYS_prlimit64,0,3,0,0,0,0)==0 &&
          call(SYS_prlimit64,0,3,0,1,0,0)==-14 &&
          call(SYS_prlimit64,0,3,(u64)limit,0,0,0)==-38 &&
          call(SYS_prlimit64,-1,3,0,(u64)limit,0,0)==-3,201);
    CHECK(call(SYS_prlimit64,0,7,0,(u64)limit,0,0)==0 &&
          limit[0]==limit[1] && limit[0]>4 && limit[0]<=64,202);
    long descriptors[64];
    for (u64 index=4;index<limit[0];index++) {
        descriptors[index]=call(SYS_openat,-100,(u64)"/data/sample",0,0,0,0);
        CHECK(descriptors[index]==(long)index,203);
    }
    CHECK(call(SYS_openat,-100,(u64)"/data/sample",0,0,0,0)==-24,204);
    for (u64 index=4;index<limit[0];index++)
        CHECK(call(SYS_close,descriptors[index],0,0,0,0,0)==0,205);
    volatile unsigned char *deep=(void *)(0x70000000UL-96*1024);
    *deep=73;
    CHECK(*deep==73 &&
          call(SYS_write,1,0x70000000UL-128*1024-1,1,0,0,0)==-14,199);
    static const char message[]="linux: explicit runtime user stack/128-KiB lower guard OK\n";
    call(SYS_write,1,(u64)message,sizeof(message)-1,0,0,0);
    if (guard) *(volatile unsigned char *)(0x70000000UL-128*1024-1)=1;
}
static void time_checks(void) {
    long before[2], after[2], wall[2], tv[2];
    int zone[2]={-1,-1};
    CHECK(call(SYS_clock_gettime,1,(u64)before,0,0,0,0)==0 &&
          before[0]>=0 && before[1]>=0 && before[1]<1000000000,193);
    CHECK(call(SYS_clock_gettime,0,(u64)wall,0,0,0,0)==0 &&
          wall[0]>=946684800L && wall[0]<4102444800L &&
          wall[1]>=0 && wall[1]<1000000000,194);
    CHECK(call(SYS_gettimeofday,(u64)tv,(u64)zone,0,0,0,0)==0 &&
          tv[0]>=wall[0] && tv[0]<=wall[0]+1 && tv[1]>=0 && tv[1]<1000000 &&
          zone[0]==0 && zone[1]==0,195);
    CHECK(call(SYS_gettimeofday,0,0,0,0,0,0)==0 &&
          call(SYS_gettimeofday,0,(u64)zone,0,0,0,0)==0 &&
          call(SYS_gettimeofday,1,0,0,0,0,0)==-14 &&
          call(SYS_gettimeofday,(u64)tv,1,0,0,0,0)==-14,196);
    CHECK(call(SYS_clock_gettime,1,0,0,0,0,0)==-14 &&
          call(SYS_clock_gettime,-1,(u64)after,0,0,0,0)==-22 &&
          call(SYS_clock_getres,1,0,0,0,0,0)==0 &&
          call(SYS_clock_getres,0,(u64)after,0,0,0,0)==0 &&
          after[0]==0 && after[1]==1000,197);
    CHECK(call(SYS_clock_gettime,1,(u64)after,0,0,0,0)==0 &&
          (after[0]>before[0] || (after[0]==before[0] && after[1]>=before[1])),198);
    static const char message[]="linux: UTC/monotonic/timeval/resolution/pointer clocks OK\n";
    call(SYS_write,1,(u64)message,sizeof(message)-1,0,0,0);
}
static void heap_checks(long fd, int large) {
    u64 base=call(SYS_brk,0,0,0,0,0,0);
    CHECK(base==0x10000000,180);
    for (u64 page=0;page<64;page++) {
        CHECK(call(SYS_brk,base+(page+1)*4096,0,0,0,0,0)==(long)(base+(page+1)*4096),181);
        *(volatile unsigned char *)(base+page*4096)=(unsigned char)(page+1);
    }
    u64 guards[47];
    int count=large?47:31;
    for (int index=0;index<count;index++) {
        long guard=call(SYS_mmap,0,4096,PROT_NONE,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
        CHECK(guard>0,182);
        guards[index]=guard;
    }
    CHECK(call(SYS_mmap,0,4096,PROT_NONE,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)==-12,183);
    CHECK(call(SYS_brk,base+65*4096,0,0,0,0,0)==(long)(base+65*4096),184);
    CHECK(call(SYS_mprotect,base+32*4096,4096,PROT_NONE,0,0,0)==-12 &&
          *(volatile unsigned char *)(base+32*4096)==33,185);
    for (int index=0;index<count;index++)
        CHECK(call(SYS_munmap,guards[index],4096,0,0,0,0)==0,186);
    CHECK(call(SYS_munmap,base+32*4096,4096,0,0,0,0)==0 &&
          call(SYS_mprotect,base+31*4096,4096,PROT_NONE,0,0,0)==0,187);
    CHECK(call(SYS_mmap,base+2*4096,4096,PROT_READ,MAP_PRIVATE|MAP_FIXED,fd,0)==(long)(base+2*4096),188);
    CHECK(call(SYS_brk,base+66*4096,0,0,0,0,0)==(long)(base+66*4096),189);
    CHECK(call(SYS_write,1,base+31*4096,1,0,0,0)==-14 &&
          call(SYS_write,1,base+32*4096,1,0,0,0)==-14 &&
          call(SYS_pread64,fd,base+2*4096,1,0,0,0)==-14,190);
    CHECK(*(volatile unsigned char *)(base+30*4096)==31 &&
          *(volatile unsigned char *)(base+33*4096)==34,191);
    CHECK(call(SYS_brk,base,0,0,0,0,0)==(long)base &&
          call(SYS_brk,base+4096,0,0,0,0,0)==(long)(base+4096) &&
          *(volatile unsigned char *)base==0 &&
          call(SYS_brk,base,0,0,0,0,0)==(long)base,192);
    static const char message[]="linux: contiguous heap growth/full VMA table/holes/protection/file isolation OK\n";
    call(SYS_write,1,(u64)message,sizeof(message)-1,0,0,0);
}
void main_linux(u64 *stack) {
    char **argv = (char **)(stack+1);
    int large_capacity=stack[0]==2 && argv[1][0]=='c';
    CHECK(call(SYS_access,(u64)"/data/sample",R_OK,0,0,0,0)==0,91);
    long fd=call(SYS_openat,-100,(u64)"/data/sample",O_CLOEXEC,0,0,0);
    CHECK(fd>=0,92);
    CHECK(call(SYS_fcntl,fd,F_GETFD,0,0,0,0)==FD_CLOEXEC &&
          call(SYS_fcntl,fd,F_SETFD,0,0,0,0)==0 &&
          call(SYS_fcntl,fd,F_GETFD,0,0,0,0)==0,108);
    if (stack[0]==2 && argv[1][0]=='f') {
        descriptor_checks(fd,argv[1][1]);
        call(SYS_exit_group,37,0,0,0,0,0);
    }
    if (stack[0]==2 && argv[1][0]=='h') {
        heap_checks(fd,argv[1][1]=='L');
        call(SYS_exit_group,37,0,0,0,0,0);
    }
    if (stack[0]==2 && argv[1][0]=='t') {
        time_checks();
        call(SYS_exit_group,37,0,0,0,0,0);
    }
    if (stack[0]==2 && argv[1][0]=='s') {
        stack_checks(argv[1][1]=='g',argv[1][1]=='0');
        call(SYS_exit_group,37,0,0,0,0,0);
    }
    u64 image=(u64)image_pages;
    image_pages[0]=23;
    image_pages[4096]=47;
    image_pages[8192]=71;
    CHECK(call(SYS_mprotect,image,0x1000000-image,PROT_NONE,0,0,0)==-12,120);
    image_pages[0]=29;
    CHECK(image_pages[4096]==47 && image_pages[8192]==71,121);
    CHECK(call(SYS_mprotect,image+1,4096,PROT_READ,0,0,0)==-22 &&
          call(SYS_mprotect,image,4096,PROT_WRITE|PROT_EXEC,0,0,0)==-38 &&
          call(SYS_mprotect,((u64)stack)&~4095UL,4096,PROT_READ,0,0,0)==-22,122);
    CHECK(call(SYS_mprotect,image+4096,4096,PROT_READ,0,0,0)==0,123);
    image_pages[0]=31;
    image_pages[8192]=73;
    CHECK(image_pages[4096]==47 &&
          call(SYS_pread64,fd,image+4096,1,0,0,0)==-14,124);
    if (stack[0]==2 && argv[1][0]=='r') image_pages[4096]=1;
    CHECK(call(SYS_mprotect,image+4096,4096,PROT_NONE,0,0,0)==0 &&
          call(SYS_write,1,image+4096,1,0,0,0)==-14,125);
    if (stack[0]==2 && argv[1][0]=='n') image_pages[4096]=1;
    CHECK(call(SYS_mprotect,image+4096,4096,PROT_READ|PROT_WRITE,0,0,0)==0,125);
    CHECK(image_pages[4096]==47 && image_pages[0]==31 && image_pages[8192]==73,126);
    image_pages[4096]=53;
    image_pages[8192]=0xb8; /* mov $42,%eax; ret */
    image_pages[8193]=42;
    image_pages[8194]=image_pages[8195]=image_pages[8196]=0;
    image_pages[8197]=0xc3;
    CHECK(call(SYS_mprotect,image+8192,4096,PROT_READ|PROT_EXEC,0,0,0)==0 &&
          ((int (*)(void))(image+8192))()==42,127);
    CHECK(call(SYS_mprotect,image+8192,4096,PROT_READ|PROT_WRITE,0,0,0)==0,128);
    if (stack[0]==2 && argv[1][0]=='x') ((void (*)(void))(image+8192))();
    image_pages[8192]=79;
    static const char protected[]="linux: image protection/none/restore/W^X/rollback OK\n";
    call(SYS_write,1,(u64)protected,sizeof(protected)-1,0,0,0);
    struct stat stat;
    CHECK(call(SYS_newfstatat,-100,(u64)"",(u64)&stat,AT_EMPTY_PATH,0,0)==0 &&
          S_ISDIR(stat.st_mode),118);
    CHECK(call(SYS_openat,fd,(u64)"sample",0,0,0,0)==-20 &&
          call(SYS_openat,0,(u64)"sample",0,0,0,0)==-20,119);
    CHECK(call(SYS_newfstatat,fd,(u64)"",(u64)&stat,AT_EMPTY_PATH,0,0)==0 &&
          stat.st_size==5003 && S_ISREG(stat.st_mode),93);
    unsigned char bytes[4];
    CHECK(call(SYS_pread64,fd,(u64)bytes,4,4094,0,0)==4 &&
          bytes[0]==4094%251 && bytes[3]==4097%251,94);
    CHECK(call(SYS_read,fd,(u64)bytes,4,0,0,0)==4 && bytes[0]==0 && bytes[3]==3,95);
    long address=call(SYS_mmap,0,12288,PROT_READ|PROT_WRITE,MAP_PRIVATE,fd,0);
    CHECK(address>0,96);
    volatile unsigned char *page=(void *)address;
    CHECK(page[0]==0 && page[4094]==4094%251 && page[5002]==5002%251 && page[5003]==0 && page[8191]==0,97);
    if (stack[0]==2 && argv[1][0]=='e') {
        page[8192]=1;
        call(SYS_exit_group,99,0,0,0,0,0);
    }
    CHECK(call(SYS_mmap,address+8192,4096,PROT_READ|PROT_WRITE,
                   MAP_PRIVATE|MAP_FIXED|MAP_ANONYMOUS,-1,0)==address+8192 && page[8192]==0,114);
    page[8192]=23;
    page[0]=0xab;
    CHECK(call(SYS_pread64,fd,(u64)bytes,1,0,0,0)==1 && bytes[0]==0,98);
    CHECK(call(SYS_mmap,address+4096,4096,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_FIXED,fd,4096)==address+4096,100);
    CHECK(page[0]==0xab && page[4096]==4096%251 && page[5003]==0 && page[8192]==23,101);
    CHECK(call(SYS_mmap,address,4096,PROT_READ,MAP_PRIVATE|MAP_FIXED,999,0)==-9 && page[0]==0xab,102);
    if (!large_capacity) CHECK(call(SYS_mmap,address,513*4096,PROT_READ,MAP_PRIVATE|MAP_FIXED,fd,0)==-12 && page[0]==0xab,103);
    CHECK(call(SYS_mmap,0,4096,PROT_READ,MAP_PRIVATE,fd,1)==-22,104);
    CHECK(call(SYS_pread64,fd,1,1,0,0,0)==-14,105);
    if (!large_capacity) {
    long heavy=call(SYS_openat,-100,(u64)"/data/heavy",0,0,0,0);
    CHECK(heavy>=0,115);
    CHECK(call(SYS_mmap,address,270*4096,PROT_READ,MAP_PRIVATE|MAP_FIXED,heavy,0)==-12 &&
          page[0]==0xab && page[4096]==4096%251 && page[8192]==23,116);
    CHECK(call(SYS_close,heavy,0,0,0,0,0)==0,117);
    }
    int guard_count=large_capacity?46:30;
    u64 guards[46];
    for (int index=0;index<guard_count;index++) {
        long guard=call(SYS_mmap,0,4096,PROT_NONE,MAP_PRIVATE|MAP_ANONYMOUS,-1,0);
        CHECK(guard>0,109);
        guards[index]=guard;
    }
    CHECK(call(SYS_mmap,address+4096,4096,PROT_READ,MAP_PRIVATE|MAP_FIXED,fd,4096)==-12 &&
          page[0]==0xab && page[4096]==4096%251,110);
    for (int index=0;index<guard_count;index++) CHECK(call(SYS_munmap,guards[index],4096,0,0,0,0)==0,111);
    if (stack[0]==2 && argv[1][0]=='l') {
        static const char ready[]="linux: file mapping cancellation ready\n";
        call(SYS_write,1,(u64)ready,sizeof(ready)-1,0,0,0);
        for (;;) {
            CHECK(call(SYS_mmap,address,8192,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_FIXED,fd,0)==address,112);
        }
    }
    CHECK(call(SYS_close,fd,0,0,0,0,0)==0 && page[4096]==4096%251,106);
    CHECK(call(SYS_munmap,address,12288,0,0,0,0)==0,107);
    static const char message[]="linux: eager file/offset/stat/EOF/private/rollback OK\n";
    call(SYS_write,1,(u64)message,sizeof(message)-1,0,0,0);
    call(SYS_exit_group,37,0,0,0,0,0);
    for (;;) {}
}
__asm__(".global _start\n_start:\nxor %ebp,%ebp\nmov %rsp,%rdi\nand $-16,%rsp\ncall main_linux\n");
