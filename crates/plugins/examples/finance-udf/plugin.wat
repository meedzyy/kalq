;; SPDX-License-Identifier: Apache-2.0
(module
 (memory (export "memory") 1)
 (global $heap (mut i32) (i32.const 1024))
 (func (export "kalq_alloc") (param $len i32) (result i32) (local $p i32)
  global.get $heap local.tee $p local.get $len i32.add global.set $heap
  global.get $heap memory.size i32.const 65536 i32.mul i32.gt_u
  if global.get $heap i32.const 65535 i32.add i32.const 65536 i32.div_u
     memory.size i32.sub memory.grow drop end
  local.get $p)
 (func (export "kalq_free") (param i32 i32))
 (func (export "fn_npv_rate") (param $in i32) (param $n i32) (param $args i32) (param $out i32) (result i32)
  (local $i i32)
  block $done loop $loop
   local.get $i local.get $n i32.ge_u br_if $done
   local.get $out local.get $i i32.const 8 i32.mul i32.add
   local.get $in local.get $n i32.const 8 i32.mul i32.add local.get $i i32.const 8 i32.mul i32.add f64.load
   f64.const 1 local.get $in local.get $i i32.const 8 i32.mul i32.add f64.load f64.add f64.div f64.store
   local.get $i i32.const 1 i32.add local.set $i br $loop
  end end i32.const 0)
 (func (export "fn_discount") (param $in i32) (param $n i32) (param $args i32) (param $out i32) (result i32)
  (local $i i32) (local $years i64) (local $base f64) (local $power f64)
  block $done loop $loop
   local.get $i local.get $n i32.ge_u br_if $done
   local.get $in local.get $n i32.const 16 i32.mul i32.add local.get $i i32.const 8 i32.mul i32.add i64.load local.set $years
   f64.const 1 local.set $power
   f64.const 1 local.get $in local.get $n i32.const 8 i32.mul i32.add local.get $i i32.const 8 i32.mul i32.add f64.load f64.add local.set $base
   block $powdone loop $pow
    local.get $years i64.eqz br_if $powdone
    local.get $years i64.const 1 i64.and i64.eqz if else local.get $power local.get $base f64.mul local.set $power end
    local.get $base local.get $base f64.mul local.set $base
    local.get $years i64.const 1 i64.shr_u local.set $years br $pow
   end end
   local.get $out local.get $i i32.const 8 i32.mul i32.add
   local.get $in local.get $i i32.const 8 i32.mul i32.add f64.load local.get $power f64.div f64.store
   local.get $i i32.const 1 i32.add local.set $i br $loop
  end end i32.const 0))
