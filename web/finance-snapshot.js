"use strict";
// Both online pages retain full typed finance aggregates in baseline state.
globalThis.validatePersonalHubFinance = s => {
 const fail=()=>{throw new Error("财务同步快照不兼容，请重新加载最新页面。");};
 if(!s||!["account","transaction","budget"].includes(s.kind)||typeof s.deleted!=="boolean"||s.deleted!==(s.data===null)||s.data&&s.data.type!==s.kind)fail();
 function check(v){
  if(Array.isArray(v))v.forEach(check);
  else if(v&&typeof v==="object")for(const[k,x]of Object.entries(v)){
   if(["initial","amount","limit"].includes(k)){
    if(typeof x!=="string"||! /^-?\d+(\.\d{1,8})?$/.test(x))fail();
    const neg=x.startsWith("-"),parts=(neg?x.slice(1):x).split(".");
    const n=(BigInt(parts[0])*100000000n+BigInt((parts[1]||"").padEnd(8,"0")))*(neg?-1n:1n);
    if(n< -9223372036854775808n||n>9223372036854775807n)fail();
   }else check(x);
  }
 }check(s.data);
};
