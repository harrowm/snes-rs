; The SPC700 boot ROM, written for snes-rs from the documented behaviour (clean room).
;
; What the main CPU sees: after reset ports 0 and 1 read $AA and $BB. The main CPU then writes
; $CC to port 0 with a destination address in ports 2/3 and a flag in port 1. The ROM echoes the
; value in port 0. A non-zero flag means a data block follows: for each byte the main CPU puts it
; in port 1 and a running counter (starting at 0) in port 0, and waits for the ROM to echo the
; counter. Writing any other value to port 0 (with a new address and flag) starts a new block. A
; zero flag means "run": the ROM jumps to the address.
        .arch spc700
        .org $FFC0

PORT0   = $F4
PORT1   = $F5
PORT2   = $F6

reset:  mov x,#$EF
        mov sp,x
        mov a,#$00           ; clear $01-$EF first, as the real boot ROM does ($00 is set below)
zero:   mov (x),a
        dec x
        bne zero
        mov PORT0,#$AA
        mov PORT1,#$BB
ready:  cmp PORT0,#$CC
        bne ready
start:  movw ya,PORT2        ; destination
        movw $00,ya
        movw ya,PORT0        ; a = command (echoed), y = flag
        mov PORT0,a
        mov x,a              ; remember it in X, so no RAM or register is touched: the main CPU may
                             ; already be sending the next byte
        mov a,y
        beq run
        mov y,#$00
        mov a,x
        mov x,#$00           ; the byte counter
wait:   cmp a,PORT0          ; wait for port 0 to change
        beq wait
        cmp x,PORT0
        bne start            ; not the next counter: a new block
        mov a,PORT1
        mov ($00)+y,a
        incw $00
        mov a,x
        mov PORT0,a          ; echo the counter
        inc x
        bra wait
run:    mov x,#$00           ; hand over with A, X and Y all zero
        jmp ($0000+x)
        .org $FFFE
        .dw reset
