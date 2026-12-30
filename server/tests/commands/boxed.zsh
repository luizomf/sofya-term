stty raw -echo
printf '\033[?2004h\033]7501;state=idle:app=APP\a\033]7501;state=done\a'
draft= menu= pastes= aside=
show() {
  local rows=${draft//$'\n'/$'\r\n  '}
  printf '\033[?2026h\033[H\033[J'
  if [[ -n $menu ]]; then
    printf 'RULE\r\n  Pick one\r\n  ❯ 1. This\033[?25l'
  elif [[ -n $draft ]]; then
    printf 'RULE\r\n❯\302\240%s\r\nRULE\033[A\033[%dG\033[?25h' $rows $(( ${#${draft##*$'\n'}} + 3 ))
  else
    printf 'RULE\r\n❯\302\240\033[2mTry something\033[m\r\nRULE\033[A\033[3G\033[?25h'
  fi
  printf '\033[?2026l'
}
show
while read -rsk 1 key; do
  if [[ $key == $'\033' ]]; then
    rest=
    while read -rsk 1 -t 0.05 key; do
      rest+=$key
      [[ $key == [a-zA-Z~] ]] && break
    done
    case $rest in
      '[200~') pastes=1 ;;
      '[201~') pastes= ;;
      '') menu= ;;
    esac
  elif [[ -n $menu ]]; then
    print -r -- "picked $key" >> sent
  elif [[ $key == $'\177' ]]; then
    draft=${draft%?}
  elif [[ $key == $'\023' ]]; then
    aside=$draft draft=
  elif [[ $key == $'\r' && -z $pastes ]]; then
    case $draft in
      *\\) draft=${draft%?}$'\n' ;;
      *@) draft+='file ' ;;
      /menu) menu=1 draft= ;;
      ?*)
        print -r -- ${draft//$'\n'/|} >> sent
        draft=$aside aside=
        printf '\033]7501;state=working\a\033]7501;state=done\a' ;;
    esac
  else
    draft+=$key
  fi
  show
done
